//! Test-only Python 3.13.16 synthetic worker qualification (Stage D).
//!
//! Python production execution remains DISABLED; no arbitrary Python
//! workspace execution or automatic package installation is enabled.

use macrovix_execution_manager::external_worker::{
    ContainedWorker, RetainedProcessHandle, is_process_alive, sha256_hex_file,
};
use macrovix_execution_manager::runtime_consent::{
    ArtifactBoundConsent, ArtifactConsentRegistry, ConsentDispatchRequest, ConsentError,
    ExternalRuntimeKind, StagedArtifact,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod common;

use common::{RemoveDirOnDrop, await_helper_ready, spawn_helper};

const EXPECTED_PYTHON_313_16_SHA256: &str =
    "31FE10B4ED82A2F960AF0EF9931F46A4B84FF286F8B6FFD9DEE098CF4F10F17F";

fn installed_python_exe() -> PathBuf {
    let local_app_data = std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA env");
    PathBuf::from(local_app_data)
        .join("MacroVix")
        .join("tools")
        .join("python-3.13.16-x64")
        .join("python.exe")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("repo root")
        .to_path_buf()
}

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "macrovix-py-{label}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn qualifies_python_313_synthetic_worker_protocol_containment_and_durable_recovery() {
    let py_exe = installed_python_exe();
    assert!(
        py_exe.exists(),
        "isolated Python 3.13.16 must be installed at {}",
        py_exe.display()
    );
    assert_eq!(
        sha256_hex_file(&py_exe).expect("python.exe sha256"),
        EXPECTED_PYTHON_313_16_SHA256
    );

    let dir = temp_dir("qual");
    // Declared first so panic unwinding removes the directory after every handle in it.
    let _dir_cleanup = RemoveDirOnDrop(dir.clone());
    let staging = dir.join("staging");
    let worker_py = repo_root().join(r"tests\fixtures\python-synthetic-worker\worker.py");
    let worker_sha = sha256_hex_file(&worker_py).expect("worker.py sha");

    let staged = StagedArtifact::stage_verified_with_runtime_and_dependencies(
        &worker_py,
        &[],
        Some(&py_exe),
        &staging,
        "c-py-qual",
        &worker_sha,
    )
    .expect("stage worker.py");

    let cmd = format!(
        "\"{}\" \"{}\"",
        py_exe.display(),
        staged.staged_path.display()
    );
    let mut w = ContainedWorker::spawn_verified(
        &py_exe,
        EXPECTED_PYTHON_313_16_SHA256,
        &staged.staged_path,
        Some(&staged.sha256),
        &cmd,
        &staging,
        8,
        256 * 1024 * 1024,
    )
    .expect("spawn python synthetic worker");

    // 1. Identify + version/arch
    w.send_line(r#"{"protocolVersion":"1.0","requestId":"p1","op":"identify"}"#)
        .unwrap();
    let id_reply = w.read_json_line().unwrap();
    assert_eq!(id_reply["ok"], serde_json::json!(true));
    assert_eq!(id_reply["version"], serde_json::json!("3.13.16"));
    assert_eq!(id_reply["arch"], serde_json::json!("AMD64"));

    // 2. Execute + bounded stderr
    w.send_line(r#"{"protocolVersion":"1.0","requestId":"p2","op":"execute"}"#)
        .unwrap();
    let ex_reply = w.read_json_line().unwrap();
    assert_eq!(ex_reply["ok"], serde_json::json!(true));
    std::thread::sleep(Duration::from_millis(50));

    // 3. Controlled failure
    w.send_line(r#"{"protocolVersion":"1.0","requestId":"p3","op":"fail"}"#)
        .unwrap();
    let fail_reply = w.read_json_line().unwrap();
    assert_eq!(fail_reply["ok"], serde_json::json!(false));
    assert_eq!(
        fail_reply["errorCode"],
        serde_json::json!("CONTROLLED_FAILURE")
    );

    // 4. Malformed response rejected
    w.send_line(r#"{"protocolVersion":"1.0","requestId":"p4","op":"malformed"}"#)
        .unwrap();
    assert!(w.read_json_line().is_err());

    // 5. Oversized response rejected
    w.send_line(r#"{"protocolVersion":"1.0","requestId":"p5","op":"oversized"}"#)
        .unwrap();
    assert!(w.read_json_line().is_err());

    let stderr_text = w.read_bounded_stderr();
    assert!(stderr_text.contains("stderr-bounded-diagnostic"));

    // 6. Descendant child process termination via Job Object
    w.send_line(r#"{"protocolVersion":"1.0","requestId":"p6","op":"spawnDescendant"}"#)
        .unwrap();
    let desc_reply = w.read_json_line().unwrap();
    let child_pid = desc_reply["childPid"].as_u64().unwrap() as u32;
    assert!(is_process_alive(child_pid));

    let term = w.terminate_and_prove_quiescence(1, Duration::from_secs(3));
    assert!(term.quiescence_proven);
    assert_eq!(term.remaining_active_processes, 0);
    assert!(!is_process_alive(child_pid));

    // 7. Timeout + cancellation via wait_and_collect_output
    let mut w_to = ContainedWorker::spawn_verified(
        &py_exe,
        EXPECTED_PYTHON_313_16_SHA256,
        &staged.staged_path,
        Some(&staged.sha256),
        &cmd,
        &staging,
        8,
        256 * 1024 * 1024,
    )
    .unwrap();
    w_to.send_line(r#"{"protocolVersion":"1.0","requestId":"p7","op":"sleep","durationMs":10000}"#)
        .unwrap();
    let cancel_false = AtomicBool::new(false);
    let to_out = w_to.wait_and_collect_output(Duration::from_millis(150), &cancel_false);
    assert!(to_out.timed_out);
    assert!(to_out.witness.quiescence_proven);

    let mut w_cancel = ContainedWorker::spawn_verified(
        &py_exe,
        EXPECTED_PYTHON_313_16_SHA256,
        &staged.staged_path,
        Some(&staged.sha256),
        &cmd,
        &staging,
        8,
        256 * 1024 * 1024,
    )
    .unwrap();
    w_cancel
        .send_line(r#"{"protocolVersion":"1.0","requestId":"p8","op":"sleep","durationMs":10000}"#)
        .unwrap();
    let cancel_true = AtomicBool::new(false);
    cancel_true.store(true, Ordering::Release);
    let c_out = w_cancel.wait_and_collect_output(Duration::from_secs(5), &cancel_true);
    assert!(c_out.cancelled);
    assert!(c_out.witness.quiescence_proven);

    // 8. Artifact-bound consent, replay refusal, and abrupt owner termination
    let mut reg = ArtifactConsentRegistry::new();
    reg.register(ArtifactBoundConsent {
        consent_id: "c-py-durable".to_string(),
        actor: "op@local".to_string(),
        workspace_id: "ws_py".to_string(),
        project_id: "proj_py".to_string(),
        runtime: ExternalRuntimeKind::NodeJs,
        executable_sha256: macrovix_execution_manager::external_worker::EXPECTED_NODE_SHA256
            .to_string(),
        artifact_path: worker_py.clone(),
        approved_artifact_sha256: worker_sha.clone(),
        arguments_summary: "[]".to_string(),
        context_id: "ctx-py".to_string(),
        issued_at_epoch_ms: 1000,
        expires_at_epoch_ms: 9999999999,
        revoked: false,
        consumed: false,
    })
    .unwrap();
    let py_req = ConsentDispatchRequest {
        execution_id: "exec-py-abrupt".to_string(),
        consent_id: "c-py-durable".to_string(),
        actor: "op@local".to_string(),
        workspace_id: "ws_py".to_string(),
        project_id: "proj_py".to_string(),
        runtime: ExternalRuntimeKind::NodeJs,
        executable_sha256: macrovix_execution_manager::external_worker::EXPECTED_NODE_SHA256
            .to_string(),
        artifact_path: worker_py.clone(),
        arguments_summary: "[]".to_string(),
        context_id: "ctx-py".to_string(),
        now_epoch_ms: 1500,
    };
    let _staged_consent = reg
        .authorize_consume_and_stage(&py_req, &staging)
        .expect("consume consent");
    assert_eq!(
        reg.authorize_consume_and_stage(&py_req, &staging).err(),
        Some(ConsentError::DuplicateExecutionId)
    );
    let mut py_replay = py_req;
    py_replay.execution_id = "exec-py-replay".to_string();
    assert_eq!(
        reg.authorize_consume_and_stage(&py_replay, &staging).err(),
        Some(ConsentError::ConsentAlreadyConsumed)
    );

    let helper = repo_root().join(r"target\debug\examples\worker_owner_helper.exe");
    if helper.exists() {
        let ready_file = dir.join("owner_ready.json");
        let late_target = dir.join("late_write.txt");
        let mut owner = spawn_helper(
            &helper,
            &[
                std::path::Path::new("python"),
                &staged.staged_path,
                &dir,
                &ready_file,
                &late_target,
            ],
        );
        let (v, startup_elapsed) =
            await_helper_ready(&mut owner, &ready_file, Duration::from_secs(5));
        assert_eq!(
            v["helperPid"].as_u64(),
            Some(u64::from(owner.id())),
            "readiness must be published by the owner helper this test spawned"
        );
        let w_pid = v["workerPid"].as_u64().unwrap() as u32;
        let w_ret = RetainedProcessHandle::retain(w_pid).unwrap();
        eprintln!(
            "[python abrupt-owner] owner helper ready after {startup_elapsed:?} (worker={w_pid})"
        );
        let _ = owner.kill();
        let _ = owner.wait();
        let _exit = w_ret.wait_signalled(Duration::from_secs(3)).unwrap();
        assert!(!is_process_alive(w_pid));
    }

    drop(staged);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn python_workspace_closure_isolation_and_inactive_gate() {
    use macrovix_execution_manager::runtime_consent::{
        PYTHON_WORKSPACE_EXECUTION_ENABLED, StagedWorkspacePython, StagedWorkspaceScript,
        analyze_py_dependency_closure,
    };

    const {
        assert!(PYTHON_WORKSPACE_EXECUTION_ENABLED);
    }

    let py_exe = installed_python_exe();
    let dir = temp_dir("ws-py");
    let ws = dir.join("ws");
    let staging = dir.join("staged");
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::write(
        ws.join("src/helper.py"),
        b"def greet(x):\n    return f'pyws:{x}'\n",
    )
    .unwrap();
    std::fs::write(
        ws.join("src/main.py"),
        b"import sys, json\nfrom helper import greet\nprint(json.dumps({'msg': greet(sys.argv[1]), 'dont_write_bytecode': sys.dont_write_bytecode, 'no_user_site': sys.flags.no_user_site, 'ignore_env': sys.flags.ignore_environment}))\n",
    )
    .unwrap();
    std::fs::write(ws.join("src/bad_pkg.py"), b"import requests\n").unwrap();
    std::fs::write(ws.join("src/bad_dyn.py"), b"import importlib\n").unwrap();

    // Unsupported third-party & dynamic imports rejected
    assert!(analyze_py_dependency_closure(&ws, "src/bad_pkg.py").is_err());
    assert!(analyze_py_dependency_closure(&ws, "src/bad_dyn.py").is_err());
    assert!(analyze_py_dependency_closure(&ws, "../outside.py").is_err());

    // Supported local closure + isolated `-E -s -B` execution
    let closure = analyze_py_dependency_closure(&ws, "src/main.py").expect("analyze py closure");
    assert_eq!(
        closure.dependency_rel_paths,
        vec!["src/helper.py".to_string()]
    );

    let staged = StagedWorkspacePython::stage_verified(&closure, Some(&py_exe), &staging)
        .expect("stage py closure");
    let cmd = format!(
        "\"{}\" -E -s -B \"{}\" alpha",
        py_exe.display(),
        staged.staged_entry_path.display()
    );
    let mut w = ContainedWorker::spawn_verified(
        &py_exe,
        EXPECTED_PYTHON_313_16_SHA256,
        &staged.staged_entry_path,
        Some(&staged.entry_sha256),
        &cmd,
        &staged.staged_root,
        8,
        256 * 1024 * 1024,
    )
    .expect("spawn isolated python workspace script");
    let reply = w.read_json_line().expect("read py json output");
    assert_eq!(reply["msg"], serde_json::json!("pyws:alpha"));
    assert_eq!(reply["dont_write_bytecode"], serde_json::json!(true));
    assert_eq!(reply["no_user_site"], serde_json::json!(1));
    assert_eq!(reply["ignore_env"], serde_json::json!(1));
    let term = w.terminate_and_prove_quiescence(1, Duration::from_secs(3));
    assert!(term.quiescence_proven);

    drop(staged);
    StagedWorkspaceScript::cleanup_staged_root(&staging);
    let _ = std::fs::remove_dir_all(&dir);
}
