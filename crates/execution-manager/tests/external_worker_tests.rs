#![cfg(windows)]

mod common;

use common::{
    ReadyFile, RemoveDirOnDrop, await_helper_ready, read_ready_file, spawn_helper,
    try_await_helper_ready,
};
use macrovix_execution_manager::external_worker::{
    ContainedWorker, EXPECTED_DOTNET_EXE, EXPECTED_DOTNET_SHA256, EXPECTED_NODE_EXE,
    EXPECTED_NODE_SHA256, MAX_WORKER_FRAME_BYTES,
};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Readiness budget for `worker_owner_helper.exe`. The unoptimized test-profile helper must
/// verify the pinned executable hash before it can spawn its worker, which costs ~8.3 s of
/// CPU for the 100 MB `node.exe`. Measured publication latency: 8.2-11.4 s on an idle host,
/// ~10 s inside the concurrent Studio suite, 29.6 s with the helper sharing one core with two
/// busy threads and 55.3 s with five. The previous 15 s budget left under 1.8x headroom and
/// expired under concurrent regression load. 90 s keeps >= 1.6x headroom over the harshest
/// observed contention (>= 7.9x over the idle worst case) while still bounding a hung
/// helper; the wait ends as soon as readiness is published.
const OWNER_HELPER_READY_TIMEOUT: Duration = Duration::from_secs(90);

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn dotnet_worker_dll() -> PathBuf {
    repo_root()
        .join(r"native\src\MacroVix.SyntheticWorker\bin\Debug\net10.0\MacroVix.SyntheticWorker.dll")
}

fn node_worker_mjs() -> PathBuf {
    repo_root().join(r"tools\workers\synthetic-node-worker.mjs")
}

fn temp_work_dir(tag: &str) -> PathBuf {
    let mut d = std::env::temp_dir();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // Process id + nanosecond timestamp: unique across concurrently running test binaries.
    d.push(format!(
        "macrovix_ext_worker_{tag}_{}_{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn qualify_protocol_and_containment(
    runtime_name: &str,
    exe: &Path,
    exe_sha: &str,
    artifact: &Path,
    cmd_line: &str,
) {
    let dir = temp_work_dir(runtime_name);

    // 1. Reject unexpected executable hash & non-absolute path
    assert!(
        ContainedWorker::spawn_verified(
            Path::new("node.exe"),
            exe_sha,
            artifact,
            None,
            cmd_line,
            &dir,
            8,
            256 * 1024 * 1024,
        )
        .is_err()
    );
    assert!(
        ContainedWorker::spawn_verified(
            exe,
            &"0".repeat(64),
            artifact,
            None,
            cmd_line,
            &dir,
            8,
            256 * 1024 * 1024,
        )
        .is_err()
    );

    // 2. Normal lifecycle: identify, execute, fail, invalid, unsupported version, oversized, noisy, malformed
    let mut w = ContainedWorker::spawn_verified(
        exe,
        exe_sha,
        artifact,
        None,
        cmd_line,
        &dir,
        8,
        256 * 1024 * 1024,
    )
    .unwrap();

    w.send_line(
        &json!({
            "protocolVersion": "1.0",
            "requestId": "r1",
            "executionId": "e1",
            "generation": 1,
            "op": "identify"
        })
        .to_string(),
    )
    .unwrap();
    let id_resp = w.read_json_line().unwrap();
    assert_eq!(id_resp["ok"], true);
    assert_eq!(id_resp["runtime"], runtime_name);
    assert!(id_resp["pid"].as_u64().unwrap() > 0);
    if runtime_name == "dotnet" {
        assert!(
            id_resp["frameworkDescription"]
                .as_str()
                .unwrap()
                .contains("10.0.15")
        );
        assert_eq!(id_resp["coreAssemblySha256"].as_str().unwrap().len(), 64);
        assert_eq!(id_resp["workerAssemblySha256"].as_str().unwrap().len(), 64);
    } else {
        assert_eq!(id_resp["nodeVersion"], "v26.13.1");
        assert_eq!(id_resp["workerSha256"].as_str().unwrap().len(), 64);
    }

    w.send_line(
        &json!({
            "protocolVersion": "1.0",
            "requestId": "r2",
            "executionId": "e1",
            "generation": 1,
            "op": "execute",
            "payload": { "x": 42 }
        })
        .to_string(),
    )
    .unwrap();
    let ok_resp = w.read_json_line().unwrap();
    assert_eq!(ok_resp["ok"], true);
    assert_eq!(ok_resp["result"]["echo"]["x"], 42);

    w.send_line(
        &json!({
            "protocolVersion": "1.0",
            "requestId": "r3",
            "executionId": "e1",
            "generation": 1,
            "op": "fail"
        })
        .to_string(),
    )
    .unwrap();
    let fail_resp = w.read_json_line().unwrap();
    assert_eq!(fail_resp["ok"], false);
    assert_eq!(fail_resp["errorCode"], "WORKER_CONTROLLED_FAILURE");

    w.send_line(
        &json!({
            "protocolVersion": "2.0",
            "requestId": "r4",
            "executionId": "e1",
            "generation": 1,
            "op": "execute"
        })
        .to_string(),
    )
    .unwrap();
    let ver_resp = w.read_json_line().unwrap();
    assert_eq!(ver_resp["errorCode"], "UNSUPPORTED_PROTOCOL_VERSION");

    w.send_line(
        &json!({
            "protocolVersion": "1.0",
            "requestId": "r5",
            "executionId": "e1",
            "generation": 1,
            "op": "unknownOp"
        })
        .to_string(),
    )
    .unwrap();
    let inv_resp = w.read_json_line().unwrap();
    assert_eq!(inv_resp["errorCode"], "INVALID_REQUEST");

    // Oversized request rejected before transport write
    assert!(
        w.send_line(&"a".repeat(MAX_WORKER_FRAME_BYTES + 1))
            .is_err()
    );

    // Malformed response rejected safely
    w.send_line(
        &json!({
            "protocolVersion": "1.0",
            "requestId": "r6",
            "executionId": "e1",
            "generation": 1,
            "op": "malformedResponse"
        })
        .to_string(),
    )
    .unwrap();
    assert!(w.read_json_line().is_err());

    let witness = w.terminate_and_prove_quiescence(0, Duration::from_secs(3));
    assert!(witness.quiescence_proven);
    assert_eq!(witness.remaining_active_processes, 0);

    // 3. Unexpected crash (exit 42)
    let mut crash_w = ContainedWorker::spawn_verified(
        exe,
        exe_sha,
        artifact,
        None,
        cmd_line,
        &dir,
        8,
        256 * 1024 * 1024,
    )
    .unwrap();
    crash_w
        .send_line(
            &json!({
                "protocolVersion": "1.0",
                "requestId": "r_crash",
                "executionId": "e_crash",
                "generation": 1,
                "op": "crash"
            })
            .to_string(),
        )
        .unwrap();
    assert!(crash_w.read_json_line().is_err());
    let crash_witness = crash_w.terminate_and_prove_quiescence(1, Duration::from_secs(3));
    assert_eq!(crash_witness.exit_code, 42);
    assert!(crash_witness.quiescence_proven);

    // 4. Descendant spawn + timeout termination + quiescence witness
    let mut desc_w = ContainedWorker::spawn_verified(
        exe,
        exe_sha,
        artifact,
        None,
        cmd_line,
        &dir,
        8,
        256 * 1024 * 1024,
    )
    .unwrap();
    desc_w
        .send_line(
            &json!({
                "protocolVersion": "1.0",
                "requestId": "r_desc",
                "executionId": "e_desc",
                "generation": 1,
                "op": "spawnDescendant",
                "durationMs": 20000
            })
            .to_string(),
        )
        .unwrap();
    let desc_ack = desc_w.read_json_line().unwrap();
    assert!(desc_ack["descendantPid"].as_u64().unwrap() > 0);
    let desc_witness = desc_w.terminate_and_prove_quiescence(137, Duration::from_millis(100));
    assert!(desc_witness.quiescence_proven);
    assert_eq!(desc_witness.remaining_active_processes, 0);
    assert!(desc_witness.total_processes_spawned >= 2);

    // 5. Late-write prevention in disposable directory
    let target_file = dir.join("late_write_marker.txt");
    let mut late_w = ContainedWorker::spawn_verified(
        exe,
        exe_sha,
        artifact,
        None,
        cmd_line,
        &dir,
        8,
        256 * 1024 * 1024,
    )
    .unwrap();
    late_w
        .send_line(
            &json!({
                "protocolVersion": "1.0",
                "requestId": "r_late",
                "executionId": "e_late",
                "generation": 1,
                "op": "lateWrite",
                "delayMs": 350,
                "durationMs": 350,
                "targetFile": target_file.to_string_lossy()
            })
            .to_string(),
        )
        .unwrap();
    let late_witness = late_w.terminate_and_prove_quiescence(137, Duration::from_millis(40));
    assert!(late_witness.quiescence_proven);
    std::thread::sleep(Duration::from_millis(450));
    assert!(
        !target_file.exists(),
        "late write occurred after Job Object termination!"
    );

    // 6. Owner termination simulation (drop ContainedWorker -> KILL_ON_JOB_CLOSE)
    let mut owner_drop_w = ContainedWorker::spawn_verified(
        exe,
        exe_sha,
        artifact,
        None,
        cmd_line,
        &dir,
        8,
        256 * 1024 * 1024,
    )
    .unwrap();
    let drop_target = dir.join("owner_drop_marker.txt");
    owner_drop_w
        .send_line(
            &json!({
                "protocolVersion": "1.0",
                "requestId": "r_drop",
                "executionId": "e_drop",
                "generation": 1,
                "op": "lateWrite",
                "delayMs": 300,
                "durationMs": 300,
                "targetFile": drop_target.to_string_lossy()
            })
            .to_string(),
        )
        .unwrap();
    drop(owner_drop_w);
    std::thread::sleep(Duration::from_millis(400));
    assert!(
        !drop_target.exists(),
        "descendant/worker survived owner drop!"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn qualifies_actual_dotnet_synthetic_worker_protocol_and_containment() {
    let dll = dotnet_worker_dll();
    assert!(
        dll.exists(),
        "Build MacroVix.SyntheticWorker.csproj before running this test"
    );
    let cmd = format!(r#""{EXPECTED_DOTNET_EXE}" "{}""#, dll.display());
    qualify_protocol_and_containment(
        "dotnet",
        Path::new(EXPECTED_DOTNET_EXE),
        EXPECTED_DOTNET_SHA256,
        &dll,
        &cmd,
    );
}

#[test]
fn qualifies_actual_nodejs_synthetic_worker_protocol_and_containment() {
    let mjs = node_worker_mjs();
    assert!(mjs.exists());
    let cmd = format!(r#""{EXPECTED_NODE_EXE}" "{}""#, mjs.display());
    qualify_protocol_and_containment(
        "javascript",
        Path::new(EXPECTED_NODE_EXE),
        EXPECTED_NODE_SHA256,
        &mjs,
        &cmd,
    );
}

#[test]
fn qualifies_abrupt_owner_process_termination_for_dotnet_and_nodejs() {
    use macrovix_execution_manager::external_worker::{RetainedProcessHandle, is_process_alive};

    // Invalid PID retention failure is distinguished from verified termination
    assert!(RetainedProcessHandle::retain(0).is_err());

    let helper_exe = repo_root().join(r"target\debug\examples\worker_owner_helper.exe");
    assert!(
        helper_exe.exists(),
        "Build worker_owner_helper example before running this test"
    );

    for (runtime, artifact) in [
        ("dotnet", dotnet_worker_dll()),
        ("javascript", node_worker_mjs()),
    ] {
        let dir = temp_work_dir(&format!("abrupt_{runtime}"));
        // Declared first so panic unwinding removes the directory after every handle in it.
        let _dir_cleanup = RemoveDirOnDrop(dir.clone());
        let ready_file = dir.join("ready.json");
        let late_target = dir.join("abrupt_late_write.txt");

        let mut child = spawn_helper(
            &helper_exe,
            &[
                Path::new(runtime),
                &artifact,
                &dir,
                &ready_file,
                &late_target,
            ],
        );
        let (ready, startup_elapsed) =
            await_helper_ready(&mut child, &ready_file, OWNER_HELPER_READY_TIMEOUT);
        assert_eq!(
            ready["helperPid"].as_u64(),
            Some(u64::from(child.id())),
            "readiness must be published by the owner helper this test spawned"
        );
        let worker_pid = ready["workerPid"].as_u64().unwrap() as u32;
        let descendant_pid = ready["descendantPid"].as_u64().unwrap() as u32;
        let helper_pid = child.id();
        eprintln!(
            "[abrupt-owner {runtime}] owner helper ready after {startup_elapsed:?} \
             (helper={helper_pid} worker={worker_pid} descendant={descendant_pid})"
        );

        // Open and retain independent kernel handles BEFORE killing the owner helper
        let worker_handle = RetainedProcessHandle::retain(worker_pid).unwrap();
        let descendant_handle = RetainedProcessHandle::retain(descendant_pid).unwrap();
        assert!(worker_handle.creation_time_100ns > 0);
        assert!(descendant_handle.creation_time_100ns > 0);
        assert!(is_process_alive(helper_pid));

        // Abruptly terminate owning helper process -> KILL_ON_JOB_CLOSE kills worker + descendant
        child.kill().unwrap();
        let _ = child.wait();

        // Wait on retained kernel handles for signalled termination (never PID absence alone)
        worker_handle
            .wait_signalled(Duration::from_secs(3))
            .expect("worker handle signalled termination");
        descendant_handle
            .wait_signalled(Duration::from_secs(3))
            .expect("descendant handle signalled termination");
        assert!(
            !is_process_alive(helper_pid),
            "{runtime} helper still alive"
        );

        std::thread::sleep(Duration::from_millis(550));
        assert!(
            !late_target.exists(),
            "{runtime} late write occurred after abrupt owner kill"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn readiness_file_reader_rejects_partial_publication() {
    let dir = temp_work_dir("ready_partial");
    let _dir_cleanup = RemoveDirOnDrop(dir.clone());
    let ready_file = dir.join("ready.json");
    assert!(matches!(read_ready_file(&ready_file), ReadyFile::Absent));
    std::fs::write(&ready_file, "").unwrap();
    assert!(matches!(
        read_ready_file(&ready_file),
        ReadyFile::Incomplete
    ));
    std::fs::write(&ready_file, "{\"helperPid\":12").unwrap();
    assert!(matches!(
        read_ready_file(&ready_file),
        ReadyFile::Incomplete
    ));
    std::fs::write(&ready_file, "[1,2]").unwrap();
    assert!(matches!(
        read_ready_file(&ready_file),
        ReadyFile::Incomplete
    ));
    std::fs::write(&ready_file, "{\"helperPid\":12}").unwrap();
    assert!(matches!(
        read_ready_file(&ready_file),
        ReadyFile::Published(_)
    ));
}

#[test]
fn helper_premature_exit_is_reported_with_code_and_output() {
    use macrovix_execution_manager::external_worker::is_process_alive;

    let dir = temp_work_dir("ready_exit");
    let _dir_cleanup = RemoveDirOnDrop(dir.clone());
    let ready_file = dir.join("ready.json");
    let helper_exe = repo_root().join(r"target\debug\examples\worker_owner_helper.exe");
    assert!(helper_exe.is_file());
    // An unsupported runtime makes the helper fail long before it publishes readiness.
    let mut helper = spawn_helper(
        &helper_exe,
        &[Path::new("unsupported"), &dir, &dir, &ready_file, &dir],
    );
    let diagnostic =
        try_await_helper_ready(&mut helper, &ready_file, OWNER_HELPER_READY_TIMEOUT).unwrap_err();
    assert!(
        diagnostic.contains("exited before publishing readiness"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("exit code: 101"), "{diagnostic}");
    assert!(
        diagnostic.contains("unsupported runtime: unsupported"),
        "{diagnostic}"
    );
    assert!(!ready_file.exists());
    assert!(!is_process_alive(helper.id()));
}

#[test]
fn helper_deadline_expiry_terminates_helper_and_reports_elapsed() {
    use macrovix_execution_manager::external_worker::is_process_alive;

    let dir = temp_work_dir("ready_deadline");
    let _dir_cleanup = RemoveDirOnDrop(dir.clone());
    let ready_file = dir.join("ready.json");
    let helper_exe = repo_root().join(r"target\debug\examples\worker_owner_helper.exe");
    let node_mjs = node_worker_mjs();
    assert!(helper_exe.is_file() && node_mjs.exists());
    let mut helper = spawn_helper(
        &helper_exe,
        &[
            Path::new("javascript"),
            &node_mjs,
            &dir,
            &ready_file,
            &dir.join("late.txt"),
        ],
    );
    // The helper cannot verify the 100 MB node.exe and publish within this budget.
    let diagnostic =
        try_await_helper_ready(&mut helper, &ready_file, Duration::from_millis(200)).unwrap_err();
    assert!(
        diagnostic.contains("did not publish readiness within 200ms"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("has been terminated"), "{diagnostic}");
    assert!(!ready_file.exists());
    assert!(
        !is_process_alive(helper.id()),
        "an expired deadline must reap the helper"
    );
}
