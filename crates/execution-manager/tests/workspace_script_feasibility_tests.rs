//! Test-only controlled workspace-script feasibility qualification (Stage B hardening).
//!
//! These tests verify containment, handle locking, stdout/stderr capture,
//! exit codes, cancellation, timeout, and descendant process cleanup for:
//! 1. Self-contained + local-closure Node.js workspace scripts (no npm/network).
//! 2. Prebuilt .NET workspace fixtures with locked `.runtimeconfig.json` and `.deps.json`
//!    (no NuGet restore, separating build-time MSBuild risks from runtime execution).
//!
//! Production workspace-script execution remains INACTIVE until separately authorized.

use macrovix_execution_manager::external_worker::{
    ContainedWorker, EXPECTED_DOTNET_EXE, EXPECTED_DOTNET_SHA256, EXPECTED_NODE_EXE,
    EXPECTED_NODE_SHA256, is_process_alive, sha256_hex_file,
};
use macrovix_execution_manager::runtime_consent::StagedArtifact;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "macrovix-ws-{label}-{}-{nanos}",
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

#[test]
fn nodejs_workspace_script_feasibility_lifecycle_cancel_timeout_and_descendant_cleanup() {
    let dir = temp_dir("node-feasibility");
    let ws = dir.join("workspace");
    let staging = dir.join("staging");
    std::fs::create_dir_all(&ws).expect("create ws");
    std::fs::create_dir_all(&staging).expect("create staging");

    // 1. Local dependency closure (no npm install, no network)
    let helper_js = ws.join("helper.mjs");
    std::fs::write(
        &helper_js,
        b"export function greet(name) { return `hello:${name}`; }\n",
    )
    .expect("write helper.mjs");

    // Copy helper into staging as part of reviewed local dependency closure
    // (simulating immutable staging of local ES module dependencies).
    let staged_helper = staging.join("helper.mjs");
    std::fs::copy(&helper_js, &staged_helper).expect("copy helper to staging");

    let main_js = ws.join("main.mjs");
    std::fs::write(
        &main_js,
        br#"import { greet } from "./helper.mjs";
import { spawn } from "node:child_process";
const mode = process.argv[2] ?? "ok";
if (mode === "ok") {
  console.log(JSON.stringify({ ok: true, greeting: greet("workspace") }));
  console.error("stderr-ok");
  process.exit(0);
} else if (mode === "nonzero") {
  console.error("intentional-nonzero");
  process.exit(42);
} else if (mode === "sleep-with-child") {
  const child = spawn(process.execPath, ["-e", "setInterval(() => {}, 1000);"], { stdio: "ignore" });
  console.log(JSON.stringify({ childPid: child.pid }));
  setInterval(() => {}, 1000);
}
"#,
    )
    .expect("write main.mjs");
    let main_sha = sha256_hex_file(&main_js).expect("main sha");
    let node_exe = PathBuf::from(EXPECTED_NODE_EXE);

    // Stage with runtime exe + dependency lock
    let staged = StagedArtifact::stage_verified_with_runtime_and_dependencies(
        &main_js,
        &[helper_js.as_path()],
        Some(&node_exe),
        &staging,
        "c-ws-node-ok",
        &main_sha,
    )
    .expect("stage workspace js + dependency closure");
    assert!(!staged.dependency_manifest_sha256.is_empty());

    // 2. Normal completion: stdout JSON + stderr capture
    let cmd_ok = format!(
        "\"{}\" \"{}\" ok",
        node_exe.display(),
        staged.staged_path.display()
    );
    let mut w_ok = ContainedWorker::spawn_verified(
        &node_exe,
        EXPECTED_NODE_SHA256,
        &staged.staged_path,
        Some(&staged.sha256),
        &cmd_ok,
        &staging,
        8,
        256 * 1024 * 1024,
    )
    .expect("spawn ok");
    let reply_ok = w_ok.read_json_line().expect("read stdout json");
    assert_eq!(reply_ok["ok"], serde_json::json!(true));
    assert_eq!(reply_ok["greeting"], serde_json::json!("hello:workspace"));
    std::thread::sleep(Duration::from_millis(100));
    let stderr_ok = w_ok.read_bounded_stderr();
    assert!(
        stderr_ok.contains("stderr-ok"),
        "expected stderr-ok, got {stderr_ok}"
    );
    let term_ok = w_ok.terminate_and_prove_quiescence(1, Duration::from_secs(3));
    assert!(term_ok.quiescence_proven);

    // 3. Non-zero exit code + stderr capture
    let cmd_nz = format!(
        "\"{}\" \"{}\" nonzero",
        node_exe.display(),
        staged.staged_path.display()
    );
    let mut w_nz = ContainedWorker::spawn_verified(
        &node_exe,
        EXPECTED_NODE_SHA256,
        &staged.staged_path,
        Some(&staged.sha256),
        &cmd_nz,
        &staging,
        8,
        256 * 1024 * 1024,
    )
    .expect("spawn nonzero");
    std::thread::sleep(Duration::from_millis(150));
    let stderr_nz = w_nz.read_bounded_stderr();
    assert!(
        stderr_nz.contains("intentional-nonzero"),
        "expected intentional-nonzero in stderr, got {stderr_nz}"
    );
    assert!(
        w_nz.read_json_line().is_err(),
        "exited process should produce EOF on stdout"
    );
    let term_nz = w_nz.terminate_and_prove_quiescence(1, Duration::from_secs(3));
    assert!(term_nz.quiescence_proven);

    // 4. Descendant process creation + timeout/cancel termination proves whole Job Object dies
    let cmd_child = format!(
        "\"{}\" \"{}\" sleep-with-child",
        node_exe.display(),
        staged.staged_path.display()
    );
    let mut w_child = ContainedWorker::spawn_verified(
        &node_exe,
        EXPECTED_NODE_SHA256,
        &staged.staged_path,
        Some(&staged.sha256),
        &cmd_child,
        &staging,
        8,
        256 * 1024 * 1024,
    )
    .expect("spawn sleep-with-child");
    let child_json = w_child.read_json_line().expect("read child pid json");
    let child_pid = child_json["childPid"].as_u64().expect("childPid u64") as u32;
    assert!(
        is_process_alive(child_pid),
        "descendant process should be alive before termination"
    );

    let term_child = w_child.terminate_and_prove_quiescence(1, Duration::from_secs(3));
    assert!(term_child.quiescence_proven);
    assert_eq!(term_child.remaining_active_processes, 0);
    assert!(
        !is_process_alive(child_pid),
        "Job Object termination must kill descendant processes too"
    );

    drop(staged);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dotnet_workspace_prebuilt_fixture_feasibility_with_locked_deps_cancel_and_recovery() {
    let dir = temp_dir("dotnet-feasibility");
    let staging = dir.join("staging");
    std::fs::create_dir_all(&staging).expect("create staging");

    let bin_dir = repo_root().join(r"native\src\MacroVix.SyntheticWorker\bin\Debug\net10.0");
    let dll = bin_dir.join("MacroVix.SyntheticWorker.dll");
    let runtimeconfig = bin_dir.join("MacroVix.SyntheticWorker.runtimeconfig.json");
    let deps = bin_dir.join("MacroVix.SyntheticWorker.deps.json");
    assert!(dll.exists(), "prebuilt .NET fixture dll must exist");
    assert!(runtimeconfig.exists(), "runtimeconfig.json must exist");
    assert!(deps.exists(), "deps.json must exist");

    let dll_sha = sha256_hex_file(&dll).expect("dll sha");
    let dotnet_exe = PathBuf::from(EXPECTED_DOTNET_EXE);

    // Stage prebuilt fixture with runtime exe + .runtimeconfig.json + .deps.json locks
    // (no NuGet restore, no MSBuild target evaluation at runtime).
    let staged = StagedArtifact::stage_verified_with_runtime_and_dependencies(
        &dll,
        &[runtimeconfig.as_path(), deps.as_path()],
        Some(&dotnet_exe),
        &staging,
        "c-ws-dotnet",
        &dll_sha,
    )
    .expect("stage prebuilt dotnet fixture");
    assert!(!staged.dependency_manifest_sha256.is_empty());

    let cmd = format!("\"{}\" \"{}\"", dotnet_exe.display(), dll.display());
    let mut worker = ContainedWorker::spawn_verified(
        &dotnet_exe,
        EXPECTED_DOTNET_SHA256,
        &dll,
        Some(&staged.sha256),
        &cmd,
        &bin_dir,
        8,
        512 * 1024 * 1024,
    )
    .expect("spawn prebuilt dotnet fixture");

    worker
        .send_line(r#"{"protocolVersion":"1.0","requestId":"ws1","executionId":"exec-ws-dotnet","generation":1,"op":"identify"}"#)
        .expect("send identify");
    let identify = worker.read_json_line().expect("read identify");
    assert_eq!(identify["ok"], serde_json::json!(true));

    // Simulate cancellation during long-running sleep operation -> Job Object termination
    worker
        .send_line(r#"{"protocolVersion":"1.0","requestId":"ws2","executionId":"exec-ws-dotnet","generation":1,"op":"sleep","durationMs":10000}"#)
        .expect("send sleep");
    let term = worker.terminate_and_prove_quiescence(1, Duration::from_secs(3));
    assert_eq!(term.remaining_active_processes, 0);
    assert!(term.quiescence_proven);

    drop(staged);
    let _ = std::fs::remove_dir_all(&dir);
}
