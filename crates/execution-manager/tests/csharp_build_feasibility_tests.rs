//! Test-only controlled C# build feasibility qualification (Stage D).
//!
//! Reviews and qualifies offline `dotnet build --no-restore` inside Windows Job Object
//! containment, separating build-time MSBuild risks (MSBuild project imports,
//! `Directory.Build.props` / `Directory.Build.targets`, custom `<UsingTask>`,
//! source generators, analyzers, SDK resolution, NuGet restore, `NuGet.Config`,
//! and `MSBUILD*` / `DOTNET_*` environment overrides) from runtime execution.
//!
//! Arbitrary production MSBuild/C# project builds remain DISABLED.

use macrovix_execution_manager::external_worker::{
    ContainedWorker, EXPECTED_DOTNET_EXE, EXPECTED_DOTNET_SHA256, sha256_hex_file,
};
use macrovix_execution_manager::runtime_consent::{
    StagedPrebuiltDotnet, StagedWorkspaceScript, analyze_prebuilt_dotnet_closure,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "macrovix-csbuild-{label}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("repo root")
        .to_path_buf()
}

fn copy_dir_all(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).expect("mkdir dst");
    for entry in std::fs::read_dir(src).expect("read_dir src").flatten() {
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copy_dir_all(&path, &target);
        } else {
            std::fs::copy(&path, &target).expect("copy file");
        }
    }
}

#[test]
fn controlled_csharp_no_restore_build_diagnostics_cancel_timeout_and_postbuild_staging() {
    let dir = temp_dir("synthetic");
    let proj_dir = dir.join("proj");
    let src_fixture = repo_root().join(r"native\src\MacroVix.SyntheticWorker");
    copy_dir_all(&src_fixture, &proj_dir);
    let _ = std::fs::remove_dir_all(proj_dir.join("bin"));

    let csproj = proj_dir.join("MacroVix.SyntheticWorker.csproj");
    let dotnet_exe = PathBuf::from(EXPECTED_DOTNET_EXE);
    assert!(csproj.exists());
    let build_temp = dir.join("build-temp");
    let nuget_empty = dir.join("nuget-empty");
    std::fs::create_dir_all(&build_temp).expect("mkdir build_temp");
    std::fs::create_dir_all(&nuget_empty).expect("mkdir nuget_empty");

    // Rewrite copied obj/ assets paths to the disposable proj_dir so `--no-restore` works offline with zero restore.
    let obj_dir = proj_dir.join("obj");
    if let Ok(entries) = std::fs::read_dir(&obj_dir) {
        let old_root = src_fixture.to_string_lossy().replace('\\', "\\\\");
        let new_root = proj_dir.to_string_lossy().replace('\\', "\\\\");
        let old_plain = src_fixture.to_string_lossy().to_string();
        let new_plain = proj_dir.to_string_lossy().to_string();
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file()
                && let Ok(txt) = std::fs::read_to_string(&p)
            {
                let updated = txt
                    .replace(&old_root, &new_root)
                    .replace(&old_plain, &new_plain);
                let _ = std::fs::write(&p, updated);
            }
        }
    }

    let build_env = vec![
        format!("TEMP={}", build_temp.display()),
        format!("TMP={}", build_temp.display()),
        format!("USERPROFILE={}", build_temp.display()),
        format!("LOCALAPPDATA={}", build_temp.display()),
        format!("APPDATA={}", build_temp.display()),
        "ProgramFiles=C:\\Program Files".to_string(),
        format!("DOTNET_CLI_HOME={}", build_temp.display()),
        format!("NUGET_PACKAGES={}", nuget_empty.display()),
    ];

    // 1. Offline `--no-restore` build inside Job Object containment (-m:1 /nodeReuse:false prevents lingering VBCSCompiler)
    let build_cmd = format!(
        "\"{}\" build \"{}\" --no-restore -c Release -m:1 -p:UseSharedCompilation=false -p:RestorePackagesConfig=false",
        dotnet_exe.display(),
        csproj.display()
    );
    let cancel = AtomicBool::new(false);
    let w_build = ContainedWorker::spawn_verified_with_extra_env(
        &dotnet_exe,
        EXPECTED_DOTNET_SHA256,
        &csproj,
        None,
        &build_cmd,
        &proj_dir,
        16,
        1024 * 1024 * 1024,
        &build_env,
    )
    .expect("spawn contained dotnet build");
    let build_out = w_build.wait_and_collect_output(Duration::from_secs(30), &cancel);
    assert_eq!(
        build_out.exit_code,
        Some(0),
        "offline --no-restore build failed: {:?}",
        build_out.stdout_lines
    );
    assert!(build_out.witness.quiescence_proven);

    // 2. Post-build artifact identity & immutable closure staging
    let closure = analyze_prebuilt_dotnet_closure(
        &proj_dir,
        "bin/Release/net10.0/MacroVix.SyntheticWorker.dll",
    )
    .expect("analyze built .NET closure");
    assert!(!closure.entry_sha256.is_empty());
    assert!(!closure.dependency_manifest_sha256.is_empty());

    let staging = dir.join("staged-postbuild");
    let staged = StagedPrebuiltDotnet::stage_verified(&closure, Some(&dotnet_exe), &staging)
        .expect("stage built .NET closure");
    assert_eq!(
        sha256_hex_file(&staged.staged_entry_path).unwrap(),
        closure.entry_sha256
    );
    drop(staged);
    StagedWorkspaceScript::cleanup_staged_root(&staging);

    // 3. Compiler error & source diagnostic capture
    let prog = proj_dir.join("Program.cs");
    let orig_prog = std::fs::read(&prog).expect("read Program.cs");
    std::fs::write(
        &prog,
        b"namespace Bad { class C { void M() { int x = \"broken\"; } } }\n",
    )
    .expect("write invalid C#");
    let w_err = ContainedWorker::spawn_verified_with_extra_env(
        &dotnet_exe,
        EXPECTED_DOTNET_SHA256,
        &csproj,
        None,
        &build_cmd,
        &proj_dir,
        16,
        1024 * 1024 * 1024,
        &build_env,
    )
    .expect("spawn failing build");
    let err_out = w_err.wait_and_collect_output(Duration::from_secs(30), &cancel);
    assert_ne!(err_out.exit_code, Some(0));
    let combined = format!(
        "{}\n{}",
        err_out.stdout_lines.join("\n"),
        err_out.stderr_lines.join("\n")
    );
    assert!(
        combined.contains("CS0029") || combined.contains("error CS"),
        "expected C# compiler diagnostic, got: {combined}"
    );
    std::fs::write(&prog, &orig_prog).expect("restore Program.cs");

    // 4. Build cancellation + Job Object descendant termination
    let cancel_flag = AtomicBool::new(false);
    let w_cancel = ContainedWorker::spawn_verified_with_extra_env(
        &dotnet_exe,
        EXPECTED_DOTNET_SHA256,
        &csproj,
        None,
        &build_cmd,
        &proj_dir,
        16,
        1024 * 1024 * 1024,
        &build_env,
    )
    .expect("spawn cancellable build");
    cancel_flag.store(true, Ordering::Release);
    let cancel_out = w_cancel.wait_and_collect_output(Duration::from_secs(10), &cancel_flag);
    assert!(cancel_out.cancelled);
    assert!(cancel_out.witness.quiescence_proven);
    assert_eq!(cancel_out.witness.remaining_active_processes, 0);

    // 5. Build timeout + Job Object descendant termination
    let w_to = ContainedWorker::spawn_verified_with_extra_env(
        &dotnet_exe,
        EXPECTED_DOTNET_SHA256,
        &csproj,
        None,
        &build_cmd,
        &proj_dir,
        16,
        1024 * 1024 * 1024,
        &build_env,
    )
    .expect("spawn timed-out build");
    let to_out = w_to.wait_and_collect_output(Duration::from_millis(10), &cancel);
    assert!(to_out.timed_out);
    assert!(to_out.witness.quiescence_proven);
    assert_eq!(to_out.witness.remaining_active_processes, 0);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage_f_csharp_build_service_lifecycle_denials_and_diagnostics() {
    use macrovix_execution_manager::csharp_build::{CSharpBuildPreviewRequest, CSharpBuildService};

    assert!(!CSharpBuildService::is_production_enabled());
    let svc = CSharpBuildService::default();

    let dir = temp_dir("cs-svc");
    let ws = dir.join("ws");
    let stg = dir.join("stg");
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::write(
        ws.join("src/Program.cs"),
        "using System;\nConsole.WriteLine(\"STAGE_F_CS_OK\");\n",
    )
    .unwrap();

    // 1. Unsupported framework & inherited Directory.Packages.props rejected (0 spawns)
    let mut bad_fw = CSharpBuildPreviewRequest {
        actor: "op@local".into(),
        workspace_id: "ws_f".into(),
        project_id: "proj_f".into(),
        build_id: "b_1".into(),
        assembly_name: "StageFApp".into(),
        target_framework: "net8.0".into(),
        source_rel_paths: vec!["src/Program.cs".into()],
        timeout_ms: 20_000,
        now_epoch_ms: 1_000,
    };
    assert!(svc.prepare_preview(&ws, &bad_fw).is_err());
    bad_fw.target_framework = "net10.0".into();

    std::fs::write(ws.join("Directory.Packages.props"), "<Project />").unwrap();
    assert!(svc.prepare_preview(&ws, &bad_fw).is_err());
    std::fs::remove_file(ws.join("Directory.Packages.props")).unwrap();

    // 2. Valid preview -> unconfirmed / expired / source-substitution refused (0 spawns)
    let prev = svc.prepare_preview(&ws, &bad_fw).expect("valid preview");
    let cancel = AtomicBool::new(false);
    assert!(
        svc.execute_build(&ws, &stg, &prev, "op@local", "ws_f", false, 1_500, &cancel)
            .is_err()
    );
    assert!(
        svc.execute_build(
            &ws,
            &stg,
            &prev,
            "op@local",
            "ws_f",
            true,
            prev.expires_at_epoch_ms + 1,
            &cancel
        )
        .is_err()
    );
    std::fs::write(ws.join("src/Program.cs"), "// substituted\n").unwrap();
    assert!(
        svc.execute_build(&ws, &stg, &prev, "op@local", "ws_f", true, 1_500, &cancel)
            .is_err()
    );
    assert_eq!(svc.spawn_attempts.load(Ordering::Acquire), 0);

    // 3. Restore valid source & execute build -> completed + verified output manifest
    std::fs::write(
        ws.join("src/Program.cs"),
        "using System;\nConsole.WriteLine(\"STAGE_F_CS_OK\");\n",
    )
    .unwrap();
    let prev_ok = svc.prepare_preview(&ws, &bad_fw).expect("valid preview 2");
    std::fs::create_dir_all(&stg).unwrap();
    let pre_csproj = stg.join("StageFApp.csproj");
    std::fs::write(&pre_csproj, &prev_ok.generated_csproj).unwrap();
    let restore_status = std::process::Command::new(
        macrovix_execution_manager::external_worker::EXPECTED_DOTNET_EXE,
    )
    .args(["restore", pre_csproj.to_str().unwrap(), "--nologo"])
    .current_dir(&stg)
    .status()
    .expect("offline restore for test fixture");
    assert!(restore_status.success());
    let res_ok = svc
        .execute_build(
            &ws, &stg, &prev_ok, "op@local", "ws_f", true, 1_500, &cancel,
        )
        .expect("build completes");
    assert_eq!(
        res_ok.lifecycle, "completed",
        "err={} diags={:?}",
        res_ok.error_message, res_ok.diagnostics
    );
    let manifest = res_ok.output_manifest.expect("output manifest");
    assert!(manifest.dll_path.exists());
    assert_eq!(manifest.dll_sha256.len(), 64);
    assert_eq!(manifest.runtimeconfig_sha256.len(), 64);
    assert_eq!(manifest.deps_sha256.len(), 64);

    // 4. Compiler error diagnostics
    std::fs::write(ws.join("src/Program.cs"), "bad syntax;\n").unwrap();
    let prev_err = svc.prepare_preview(&ws, &bad_fw).expect("err preview");
    let res_err = svc
        .execute_build(
            &ws, &stg, &prev_err, "op@local", "ws_f", true, 1_500, &cancel,
        )
        .expect("build fails cleanly");
    assert_eq!(res_err.lifecycle, "failed");
    assert!(!res_err.diagnostics.is_empty());
    assert_eq!(res_err.diagnostics[0].severity, "error");

    // 5. Cancellation
    std::fs::write(
        ws.join("src/Program.cs"),
        "using System;\nConsole.WriteLine(\"CANCEL\");\n",
    )
    .unwrap();
    let prev_c = svc.prepare_preview(&ws, &bad_fw).expect("cancel preview");
    let c_flag = AtomicBool::new(true);
    let res_c = svc
        .execute_build(&ws, &stg, &prev_c, "op@local", "ws_f", true, 1_500, &c_flag)
        .expect("cancelled build");
    assert!(res_c.cancelled);
    assert!(res_c.quiescence_proven);

    let _ = std::fs::remove_dir_all(&dir);
}
