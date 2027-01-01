use std::path::{Path, PathBuf};
use std::process::Command;

fn sha256_hex(bytes: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let mut msg = bytes.to_vec();
    let bit_len = (bytes.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in w.iter_mut().take(16).enumerate() {
            let j = i * 4;
            *word = u32::from_be_bytes([chunk[j], chunk[j + 1], chunk[j + 2], chunk[j + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(out, "{word:08x}");
    }
    out
}

fn build_and_stage_watchdog() {
    let manifest_dir =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("workspace root");
    let watchdog_src = workspace_root
        .join("crates")
        .join("job-watchdog")
        .join("src")
        .join("main.rs");
    let watchdog_toml = workspace_root
        .join("crates")
        .join("job-watchdog")
        .join("Cargo.toml");
    println!("cargo:rerun-if-changed={}", watchdog_src.display());
    println!("cargo:rerun-if-changed={}", watchdog_toml.display());

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let profile = std::env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());
    let target = std::env::var("TARGET").expect("TARGET");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let wd_target_dir = out_dir.join("watchdog-target");

    let mut cmd = Command::new(&cargo);
    cmd.current_dir(workspace_root).args([
        "build",
        "--locked",
        "--offline",
        "-p",
        "macrovix-job-watchdog",
        "--target-dir",
    ]);
    cmd.arg(&wd_target_dir);
    if profile == "release" {
        cmd.arg("--release");
    }
    let status = cmd
        .status()
        .expect("invoke cargo build for macrovix-job-watchdog");
    assert!(
        status.success(),
        "failed to build macrovix-job-watchdog companion binary"
    );

    let exe_suffix = if target.contains("windows") {
        ".exe"
    } else {
        ""
    };
    let built_exe = wd_target_dir
        .join(&profile)
        .join(format!("macrovix-job-watchdog{exe_suffix}"));
    let bytes = std::fs::read(&built_exe).expect("read built macrovix-job-watchdog executable");
    let digest = sha256_hex(&bytes);

    // Stage for Tauri externalBin bundling.
    let binaries_dir = manifest_dir.join("binaries");
    std::fs::create_dir_all(&binaries_dir).expect("create binaries dir");
    let external_bin = binaries_dir.join(format!("macrovix-job-watchdog-{target}{exe_suffix}"));
    std::fs::copy(&built_exe, &external_bin).expect("copy watchdog externalBin");

    // Stage right next to macrovix-studio.exe in workspace target/<profile>.
    let studio_profile_dir = workspace_root.join("target").join(&profile);
    std::fs::create_dir_all(&studio_profile_dir).expect("create target profile dir");
    let sidecar = studio_profile_dir.join(format!("macrovix-job-watchdog{exe_suffix}"));
    std::fs::copy(&built_exe, &sidecar).expect("copy watchdog sidecar");

    println!("cargo:rustc-env=MACROVIX_WATCHDOG_SHA256={digest}");
    println!(
        "cargo:rustc-env=MACROVIX_WATCHDOG_TEST_BIN={}",
        sidecar.display()
    );
}

fn main() {
    build_and_stage_watchdog();

    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "load_settings",
            "save_settings",
            "connect_mock",
            "disconnect_mock",
            "workbench_list_projects",
            "workbench_project_state",
            "workbench_list_directory",
            "workbench_read_document",
            "workbench_export_document_pair",
            "workbench_create_project",
            "workbench_save_document",
            "workbench_rename_document",
            "workbench_delete_document",
            "workbench_import_document_pair",
            "workbench_save_editor_session",
            "workbench_save_layout",
            "workbench_save_recovery_buffer",
            "workbench_discard_recovery_buffer",
            "language_analyze",
            "language_completion",
            "language_hover",
            "language_signature",
            "language_workspace_symbols",
            "language_rename_impact",
            "metadata_query",
            "git_status",
            "git_diff",
            "git_stage",
            "git_commit",
            "form_validate",
            "form_resolve_events",
            "workflow_validate",
            "workflow_simulate",
            "execution_run",
            "build_workspace_preview",
            "build_workspace_run",
            "build_workspace_cancel",
            "build_workspace_status",
            "build_workspace_resolve_recovery",
            "debug_external_start",
            "debug_external_command",
            "debug_external_resolve_recovery",
            "batch_external_run",
            "batch_external_resolve_recovery",
            "execution_cancel",
            "execution_status",
            "execution_resolve_recovery",
            "debug_session_start",
            "debug_session_step",
            "batch_run",
            "ai_context_preview",
            "ai_context_decide",
            "ai_tool_decide",
            "ai_proposal_decide",
            "ai_proposal_apply",
            "ai_cancel",
            "ai_settings_get",
            "ai_settings_set",
            "workspace_access_get",
            "workspace_access_grant",
            "workspace_access_revoke",
        ]),
    ))
    .expect("Studio Tauri build configuration");
}
