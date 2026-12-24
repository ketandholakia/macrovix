#![cfg(windows)]

//! Test-only helper process that owns a `ContainedWorker` Job Object,
//! launches the `.NET` or `Node.js` synthetic worker + descendant tree,
//! atomically publishes a deterministic sync file (`ready_file`), and blocks
//! so the parent test harness can abruptly terminate this helper process and
//! independently verify `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
//!
//! Before the worker can be spawned this helper verifies the pinned executable
//! hash. That check is CPU-bound and slow in the unoptimized test profile
//! (several seconds for the 100 MB `node.exe`), so readiness publication is
//! expected to lag process start; parents must wait on the published file
//! rather than assume a fixed startup time.

use macrovix_execution_manager::external_worker::{
    ContainedWorker, EXPECTED_DOTNET_EXE, EXPECTED_DOTNET_SHA256, EXPECTED_NODE_EXE,
    EXPECTED_NODE_SHA256,
};
use serde_json::json;
use std::path::Path;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 6 {
        eprintln!(
            "usage: worker_owner_helper <dotnet|javascript> <artifact> <work_dir> <ready_file> <late_write_target>"
        );
        std::process::exit(2);
    }
    let runtime = &args[1];
    let artifact = Path::new(&args[2]);
    let work_dir = Path::new(&args[3]);
    let ready_file = Path::new(&args[4]);
    let late_write_target = &args[5];

    let py_exe_buf = std::env::var_os("LOCALAPPDATA")
        .map(|l| std::path::PathBuf::from(l).join(r"MacroVix\tools\python-3.13.16-x64\python.exe"))
        .unwrap_or_default();
    let (exe, exe_sha, cmd_line) = match runtime.as_str() {
        "dotnet" => (
            Path::new(EXPECTED_DOTNET_EXE),
            EXPECTED_DOTNET_SHA256,
            format!(r#""{EXPECTED_DOTNET_EXE}" "{}""#, artifact.display()),
        ),
        "javascript" => (
            Path::new(EXPECTED_NODE_EXE),
            EXPECTED_NODE_SHA256,
            format!(r#""{EXPECTED_NODE_EXE}" "{}""#, artifact.display()),
        ),
        "python" => (
            py_exe_buf.as_path(),
            "31FE10B4ED82A2F960AF0EF9931F46A4B84FF286F8B6FFD9DEE098CF4F10F17F",
            format!(r#""{}" "{}""#, py_exe_buf.display(), artifact.display()),
        ),
        other => panic!("unsupported runtime: {other}"),
    };

    let mut worker = ContainedWorker::spawn_verified(
        exe,
        exe_sha,
        artifact,
        None,
        &cmd_line,
        work_dir,
        8,
        256 * 1024 * 1024,
    )
    .expect("spawn_verified");

    worker
        .send_line(
            &json!({
                "protocolVersion": "1.0",
                "requestId": "helper_spawn",
                "executionId": "exec_owner_kill",
                "generation": 1,
                "op": "spawnDescendant",
                "durationMs": 500,
                "targetFile": late_write_target
            })
            .to_string(),
        )
        .expect("send spawnDescendant");

    let ack = worker.read_json_line().expect("read spawnDescendant ack");
    let descendant_pid = ack["descendantPid"].as_u64().unwrap_or(0) as u32;
    assert!(descendant_pid > 0, "expected non-zero descendantPid");

    let sync_payload = json!({
        "helperPid": std::process::id(),
        "workerPid": worker.root_pid,
        "descendantPid": descendant_pid
    });
    // Publish atomically: write a sibling temporary file, then rename it over the
    // readiness path so a polling parent never observes an empty or partial file.
    let mut staged_ready = ready_file.as_os_str().to_os_string();
    staged_ready.push(format!(".{}.tmp", std::process::id()));
    std::fs::write(&staged_ready, sync_payload.to_string()).expect("write staged ready_file");
    std::fs::rename(&staged_ready, ready_file).expect("publish ready_file");

    // Hold the Job Object handle open until abruptly terminated by parent test.
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}
