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

    // Restore this dependency-free disposable SDK fixture into its isolated
    // staging directory first; the production build command itself remains
    // `--no-restore` and consumes only these locally generated assets.
    let restore = std::process::Command::new(&dotnet_exe)
        .args([
            "restore",
            csproj.to_string_lossy().as_ref(),
            "--ignore-failed-sources",
            "-p:NuGetAudit=false",
        ])
        .current_dir(&proj_dir)
        .env("TEMP", &build_temp)
        .env("TMP", &build_temp)
        .env("USERPROFILE", &build_temp)
        .env("LOCALAPPDATA", &build_temp)
        .env("APPDATA", &build_temp)
        .env("NUGET_PACKAGES", &nuget_empty)
        .env("DOTNET_CLI_HOME", &build_temp)
        .env("DOTNET_MULTILEVEL_LOOKUP", "0")
        .output()
        .expect("restore disposable synthetic worker fixture");
    assert!(
        restore.status.success(),
        "fixture restore failed: {} {}",
        String::from_utf8_lossy(&restore.stdout),
        String::from_utf8_lossy(&restore.stderr)
    );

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
fn stage_f_hard_linked_source_is_refused() {
    use macrovix_execution_manager::csharp_build::{CSharpBuildPreviewRequest, CSharpBuildService};
    let dir = temp_dir("hardlink");
    std::fs::write(dir.join("Program.cs"), "System.Console.WriteLine(1);").unwrap();
    // Do not silently skip an OS fixture-creation failure: it is a qualification blocker.
    std::fs::hard_link(dir.join("Program.cs"), dir.join("Alias.cs"))
        .expect("Creating an actual NTFS hard-link fixture is required for this qualification");
    let service = CSharpBuildService::default();
    assert!(
        service
            .prepare_preview(
                &dir,
                &CSharpBuildPreviewRequest {
                    actor: "op@local".into(),
                    workspace_id: "ws_f".into(),
                    project_id: "proj_f".into(),
                    build_id: "hardlink_denied".into(),
                    assembly_name: "HardLinkApp".into(),
                    target_framework: "net10.0".into(),
                    source_rel_paths: vec!["Program.cs".into()],
                    timeout_ms: 20_000,
                    now_epoch_ms: 1_000,
                }
            )
            .is_err()
    );
    assert_eq!(service.spawn_attempts.load(Ordering::Acquire), 0);
}

#[test]
fn stage_f_csharp_build_service_lifecycle_denials_and_diagnostics() {
    use macrovix_execution_manager::csharp_build::{
        CSharpBuildPreviewRequest, CSharpBuildService, safe_cleanup_build_staging,
        validate_build_identifier,
    };

    assert!(CSharpBuildService::is_production_enabled());
    let svc = CSharpBuildService::default();

    let dir = temp_dir("cs-svc");
    let ws = dir.join("ws");
    let stg_base = dir.join("stg-base");
    std::fs::create_dir_all(ws.join("src")).unwrap();
    let sentinel_outside = dir.join("sentinel_keep.txt");
    std::fs::write(&sentinel_outside, b"DO_NOT_DELETE").unwrap();

    let exec_sentinel = dir.join("should_never_execute.txt");
    let prog_src = format!(
        "using System;\nusing System.IO;\nFile.WriteAllText(@\"{}\", \"EXECUTED\");\nConsole.WriteLine(\"STAGE_F_CS_OK\");\n",
        exec_sentinel.display()
    );
    std::fs::write(ws.join("src/Program.cs"), prog_src.as_bytes()).unwrap();

    // 1. Identifier, path-prefix, traversal, and reserved-name rejections (0 spawns)
    for bad_id in [
        "../escape",
        "a\\b",
        "C:\\Windows",
        "\\\\?\\C:\\temp",
        "C:rel",
        "",
    ] {
        assert!(
            validate_build_identifier(bad_id).is_err(),
            "expected invalid build_id: {bad_id}"
        );
    }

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

    for bad_src in [
        "../outside.cs",
        "C:rel.cs",
        "C:\\abs.cs",
        "\\\\srv\\share\\a.cs",
        "CON.cs",
        "src/$(Injected).cs",
        "src/%2e%2e.cs",
        "src/*.cs",
        "src/?.cs",
        "src/control\nname.cs",
    ] {
        let mut r = bad_fw.clone();
        r.source_rel_paths = vec![bad_src.into()];
        assert!(
            svc.prepare_preview(&ws, &r).is_err(),
            "expected invalid source path: {bad_src}"
        );
    }

    std::fs::write(ws.join("Directory.Packages.props"), "<Project />").unwrap();
    assert!(svc.prepare_preview(&ws, &bad_fw).is_err());
    std::fs::remove_file(ws.join("Directory.Packages.props")).unwrap();

    // 2. Valid preview -> unpredictable IDs & backend-generated staging dir name
    let prev = svc.prepare_preview(&ws, &bad_fw).expect("valid preview");
    assert!(prev.preview_id.starts_with("csb_prev_"));
    assert_eq!(prev.preview_id.len(), "csb_prev_".len() + 64);
    assert!(prev.staging_dir_name.starts_with("csb_stg_"));
    assert!(!prev.staging_dir_name.contains(&bad_fw.build_id));

    let cancel = AtomicBool::new(false);
    assert!(
        svc.execute_build(
            &ws, &stg_base, &prev, "op@local", "ws_f", false, 1_500, &cancel
        )
        .is_err()
    );
    assert!(
        svc.execute_build(
            &ws,
            &stg_base,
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
        svc.execute_build(
            &ws, &stg_base, &prev, "op@local", "ws_f", true, 1_500, &cancel
        )
        .is_err()
    );
    assert_eq!(svc.spawn_attempts.load(Ordering::Acquire), 0);

    // 3. Safe cleanup refuses escape / wrong-owner deletion and preserves sentinel file
    std::fs::create_dir_all(&stg_base).unwrap();
    assert!(safe_cleanup_build_staging(&stg_base, &dir, None).is_err());
    assert!(safe_cleanup_build_staging(&stg_base, &stg_base, None).is_err());
    let wrong_owner_dir = stg_base.join("other_dir");
    std::fs::create_dir_all(&wrong_owner_dir).unwrap();
    std::fs::write(wrong_owner_dir.join("keep.txt"), b"KEEP").unwrap();
    assert!(
        safe_cleanup_build_staging(&stg_base, &wrong_owner_dir, Some(&prev.preview_id)).is_err()
    );
    assert!(sentinel_outside.exists());
    assert!(wrong_owner_dir.join("keep.txt").exists());

    // 4. Fresh production-style build WITHOUT any test-side dotnet restore -> completed + manifest, zero auto-execution
    // Staging ancestors are outside the workspace: MSBuild must not import their configuration.
    std::fs::write(
        stg_base.join("global.json"),
        r#"{"sdk":{"version":"0.0.001","rollForward":"disable"}}"#,
    )
    .unwrap();
    for inherited in [
        "Directory.Build.props",
        "Directory.Build.targets",
        "Directory.Packages.props",
    ] {
        std::fs::write(
            stg_base.join(inherited),
            "<Project><PropertyGroup><TargetFramework>net0.0</TargetFramework></PropertyGroup><Target Name=\"RejectInheritedImport\" BeforeTargets=\"Restore;Build\"><Error Text=\"Staging ancestor configuration was imported\" /></Target></Project>",
        ).unwrap();
    }
    std::fs::write(ws.join("src/Program.cs"), prog_src.as_bytes()).unwrap();
    let prev_ok = svc.prepare_preview(&ws, &bad_fw).expect("valid preview 2");
    let res_ok = svc
        .execute_build(
            &ws, &stg_base, &prev_ok, "op@local", "ws_f", true, 1_500, &cancel,
        )
        .expect("fresh build completes without manual restore");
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
    assert!(
        !exec_sentinel.exists(),
        "Build must never auto-execute compiled output"
    );

    // 5. Compiler error diagnostics
    std::fs::write(ws.join("src/Program.cs"), "bad syntax;\n").unwrap();
    let prev_err = svc.prepare_preview(&ws, &bad_fw).expect("err preview");
    let res_err = svc
        .execute_build(
            &ws, &stg_base, &prev_err, "op@local", "ws_f", true, 1_500, &cancel,
        )
        .expect("build fails cleanly");
    assert_eq!(res_err.lifecycle, "failed");
    assert!(!res_err.diagnostics.is_empty());
    assert_eq!(res_err.diagnostics[0].severity, "error");

    // 6. Pre-spawn cancellation & timeout
    std::fs::write(
        ws.join("src/Program.cs"),
        "using System;\nConsole.WriteLine(\"CANCEL\");\n",
    )
    .unwrap();
    let prev_c = svc.prepare_preview(&ws, &bad_fw).expect("cancel preview");
    let c_flag = AtomicBool::new(true);
    let res_c = svc
        .execute_build(
            &ws, &stg_base, &prev_c, "op@local", "ws_f", true, 1_500, &c_flag,
        )
        .expect("cancelled build");
    assert!(res_c.cancelled);
    assert!(res_c.quiescence_proven);

    let mut to_req = bad_fw.clone();
    to_req.build_id = "b_to".into();
    to_req.timeout_ms = 10; // Clamped to 1_000 in prepare_preview; test direct 1ms timeout on preview
    let mut prev_to = svc.prepare_preview(&ws, &to_req).expect("timeout preview");
    prev_to.timeout_ms = 10;
    let res_to = svc
        .execute_build(
            &ws, &stg_base, &prev_to, "op@local", "ws_f", true, 1_500, &cancel,
        )
        .expect("timed-out build");
    assert!(res_to.timed_out);
    assert_eq!(res_to.lifecycle, "unknown");
    assert!(res_to.quiescence_proven);

    assert!(sentinel_outside.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage_f_vb_build_service_language_partition_and_live_vbproj_build() {
    use macrovix_execution_manager::csharp_build::{CSharpBuildPreviewRequest, CSharpBuildService};
    use macrovix_execution_manager::runtime_consent::BuildLanguage;

    assert!(CSharpBuildService::is_production_enabled());
    let svc = CSharpBuildService::default();

    let dir = temp_dir("vb-svc");
    let ws = dir.join("ws");
    let stg_base = dir.join("stg-base");
    std::fs::create_dir_all(ws.join("src")).unwrap();

    let exec_sentinel = dir.join("vb_should_never_execute.txt");
    let program_src = format!(
        "Option Strict On\nImports System.IO\nModule Program\n    Sub Main()\n        File.WriteAllText(\"{}\", \"EXECUTED\")\n        Console.WriteLine(Util.Add(2, 3))\n    End Sub\nEnd Module\n",
        exec_sentinel.display()
    );
    std::fs::write(ws.join("src/Program.vb"), program_src.as_bytes()).unwrap();
    std::fs::write(
        ws.join("src/Util.vb"),
        b"Option Strict On\nModule Util\n    Public Function Add(a As Integer, b As Integer) As Integer\n        Return a + b\n    End Function\nEnd Module\n",
    )
    .unwrap();

    let base_req = CSharpBuildPreviewRequest {
        actor: "op@local".into(),
        workspace_id: "ws_f".into(),
        project_id: "proj_vb".into(),
        build_id: "b_vb".into(),
        assembly_name: "StageFVbApp".into(),
        target_framework: "net10.0".into(),
        source_rel_paths: vec!["src/Program.vb".into(), "src/Util.vb".into()],
        timeout_ms: 60_000,
        now_epoch_ms: 1_000,
    };

    // 1. Language partition: VB preview issued, generated project binds the .vb items
    let prev = svc.prepare_preview(&ws, &base_req).expect("VB preview");
    assert_eq!(prev.language, BuildLanguage::Vb);
    assert!(prev.generated_csproj.contains("src/Program.vb"));
    assert!(prev.generated_csproj.contains("src/Util.vb"));

    // 2. Mixed C#/VB sets refused; unrecognized extensions in a VB set keep fail-closed behavior
    let mut mixed = base_req.clone();
    mixed.source_rel_paths = vec!["src/Program.vb".into(), "src/Util.cs".into()];
    assert!(svc.prepare_preview(&ws, &mixed).is_err());

    let mut unrecognized = base_req.clone();
    unrecognized.source_rel_paths = vec!["src/Program.vb".into(), "src/readme.txt".into()];
    assert!(svc.prepare_preview(&ws, &unrecognized).is_err());

    // 3. VB path gauntlet (traversal, absolute paths, reserved names, injection) refused
    for bad_src in [
        "../escape.vb",
        "C:\\abs.vb",
        "CON.vb",
        "src/$(Injected).vb",
        "src/*.vb",
    ] {
        let mut r = base_req.clone();
        r.source_rel_paths = vec![bad_src.into()];
        assert!(
            svc.prepare_preview(&ws, &r).is_err(),
            "expected invalid VB path: {bad_src}"
        );
    }

    // 4. Live VB.NET build inside Job Object containment (generous budget: load-robust).
    //    Staging ancestors stay outside the workspace: MSBuild must not import their config.
    std::fs::create_dir_all(&stg_base).unwrap();
    std::fs::write(
        stg_base.join("global.json"),
        r#"{"sdk":{"version":"0.0.001","rollForward":"disable"}}"#,
    )
    .unwrap();
    for inherited in [
        "Directory.Build.props",
        "Directory.Build.targets",
        "Directory.Packages.props",
    ] {
        std::fs::write(
            stg_base.join(inherited),
            "<Project><PropertyGroup><TargetFramework>net0.0</TargetFramework></PropertyGroup><Target Name=\"RejectInheritedImport\" BeforeTargets=\"Restore;Build\"><Error Text=\"Staging ancestor configuration was imported\" /></Target></Project>",
        )
        .unwrap();
    }
    let cancel = AtomicBool::new(false);
    let res = svc
        .execute_build(
            &ws, &stg_base, &prev, "op@local", "ws_f", true, 1_500, &cancel,
        )
        .expect("live VB build completes");
    assert_eq!(
        res.lifecycle, "completed",
        "err={} diags={:?}",
        res.error_message, res.diagnostics
    );
    let manifest = res.output_manifest.expect("output manifest");
    assert_eq!(manifest.dll_sha256.len(), 64);
    assert_eq!(manifest.runtimeconfig_sha256.len(), 64);
    assert_eq!(manifest.deps_sha256.len(), 64);
    assert!(
        !exec_sentinel.exists(),
        "Build must never auto-execute compiled output"
    );

    // 5. Staged project file uses the .vbproj extension; compiled artifacts landed in staging
    let staging_root = stg_base.join(&prev.staging_dir_name);
    assert!(staging_root.join("StageFVbApp.vbproj").is_file());
    assert!(
        staging_root
            .join("bin/Debug/net10.0/StageFVbApp.dll")
            .is_file()
    );

    // 6. VB compiler diagnostics flow back cleanly (BC-coded MSBuild diagnostics)
    std::fs::write(
        ws.join("src/Program.vb"),
        b"Option Strict On\nModule Program\n    Sub Main()\n        Console.WriteLine(UndefinedName)\n    End Sub\nEnd Module\n",
    )
    .unwrap();
    let prev_err = svc
        .prepare_preview(&ws, &base_req)
        .expect("VB error preview");
    let res_err = svc
        .execute_build(
            &ws, &stg_base, &prev_err, "op@local", "ws_f", true, 1_500, &cancel,
        )
        .expect("VB build fails cleanly");
    assert_eq!(res_err.lifecycle, "failed");
    assert!(
        res_err
            .diagnostics
            .iter()
            .any(|d| d.severity == "error" && d.code.starts_with("BC")),
        "expected VB compiler diagnostic, got {:?}",
        res_err.diagnostics
    );

    let _ = std::fs::remove_dir_all(&dir);
}
