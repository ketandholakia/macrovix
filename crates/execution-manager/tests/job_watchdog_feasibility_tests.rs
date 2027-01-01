//! Native feasibility tests for F1-R5 Crash-Safe Job Object Watchdog (test-only).
//! Exercises real Windows Job Object handle duplication, owner monitoring,
//! parent+child+grandchild termination, QueryInformationJobObject accounting,
//! and fail-closed watchdog/owner crash modes.

#![cfg(windows)]

mod common;

use common::{RemoveDirOnDrop, await_helper_ready, spawn_helper};
use macrovix_execution_manager::external_worker::is_process_alive;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "macrovix-wd-proto-{label}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir temp");
    dir
}

fn example_exe(name: &str) -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.parent().unwrap().parent().unwrap();
    let exe = repo_root
        .join("target")
        .join("debug")
        .join("examples")
        .join(format!("{name}.exe"));
    assert!(
        exe.is_file(),
        "Build example {name} first: cargo build -p macrovix-execution-manager --example {name}"
    );
    exe
}

#[test]
fn f1_r5_watchdog_proves_grandchild_quiescence_on_abrupt_owner_crash() {
    let dir = temp_dir("crash");
    // Declared first so panic unwinding removes the directory after every handle in it.
    let _dir_cleanup = RemoveDirOnDrop(dir.clone());
    let owner_exe = example_exe("job_owner_proto");
    let watchdog_exe = example_exe("job_watchdog_proto");
    let probe_exe = example_exe("containment_probe_helper");
    let evidence_path = dir.join("quiescence_evidence.json");
    let ready_path = dir.join("owner_ready.json");

    let mut owner = spawn_helper(
        &owner_exe,
        &[&watchdog_exe, &probe_exe, &evidence_path, &ready_path],
    );
    let (ready, startup_elapsed) =
        await_helper_ready(&mut owner, &ready_path, Duration::from_secs(15));
    eprintln!("[watchdog crash] owner ready after {startup_elapsed:?}");
    assert!(ready["activeProcesses"].as_u64().unwrap() >= 3);
    assert_eq!(ready["watchdogReady"]["ready"].as_bool(), Some(true));

    let watchdog_pid = ready["watchdogReady"]["watchdogPid"].as_u64().unwrap() as u32;
    let parent_pid = ready["probe"]["parentPid"].as_u64().unwrap() as u32;
    let child_pid = ready["probe"]["childPid"].as_u64().unwrap() as u32;
    let grandchild_pid = ready["grandchildPid"].as_u64().unwrap() as u32;
    assert!(is_process_alive(watchdog_pid));
    assert!(is_process_alive(parent_pid));
    assert!(is_process_alive(child_pid));
    assert!(is_process_alive(grandchild_pid));

    // Abruptly terminate owner process while descendants are active
    owner.kill().expect("kill owner");
    let _ = owner.wait();

    // Wait for watchdog to terminate job, observe ActiveProcesses == 0, and persist evidence
    let ev_deadline = Instant::now() + Duration::from_secs(10);
    while !evidence_path.exists() && Instant::now() < ev_deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        evidence_path.exists(),
        "watchdog did not persist quiescence evidence"
    );

    let ev: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&evidence_path).unwrap()).unwrap();
    assert_eq!(ev["quiescenceProven"].as_bool(), Some(true));
    assert_eq!(ev["activeProcesses"].as_u64(), Some(0));
    assert!(ev["totalProcesses"].as_u64().unwrap() >= 3);
    assert_eq!(ev["watchdogPid"].as_u64(), Some(u64::from(watchdog_pid)));

    // Confirm parent, child, grandchild, and watchdog all exited cleanly
    let exit_deadline = Instant::now() + Duration::from_secs(3);
    while (is_process_alive(parent_pid)
        || is_process_alive(child_pid)
        || is_process_alive(grandchild_pid)
        || is_process_alive(watchdog_pid))
        && Instant::now() < exit_deadline
    {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(!is_process_alive(parent_pid));
    assert!(!is_process_alive(child_pid));
    assert!(!is_process_alive(grandchild_pid));
    assert!(!is_process_alive(watchdog_pid));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn f1_r5_watchdog_failure_modes_remain_fail_closed() {
    let owner_exe = example_exe("job_owner_proto");
    let watchdog_exe = example_exe("job_watchdog_proto");
    let probe_exe = example_exe("containment_probe_helper");

    // 1. Watchdog initialization failure blocks worker execution (fail-closed)
    {
        let dir = temp_dir("initfail");
        let evidence_path = dir.join("ev.json");
        let ready_path = dir.join("ready.json");
        let status = Command::new(&owner_exe)
            .arg(&watchdog_exe)
            .arg(&probe_exe)
            .arg(&evidence_path)
            .arg(&ready_path)
            .arg("--fail-watchdog-init")
            .status()
            .expect("run owner with failing watchdog init");
        assert!(!status.success());
        assert!(
            !ready_path.exists(),
            "worker must not start if watchdog init fails"
        );
        assert!(
            !evidence_path.exists(),
            "no false quiescence evidence on init failure"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // 2. Watchdog crash before persisting evidence leaves recovery fail-closed
    {
        let dir = temp_dir("wdcrash");
        let _dir_cleanup = RemoveDirOnDrop(dir.clone());
        let evidence_path = dir.join("ev.json");
        let ready_path = dir.join("ready.json");
        let mut owner = spawn_helper(
            &owner_exe,
            &[
                &watchdog_exe,
                &probe_exe,
                &evidence_path,
                &ready_path,
                std::path::Path::new("--crash-watchdog-before-persist"),
            ],
        );
        let (ready, _) = await_helper_ready(&mut owner, &ready_path, Duration::from_secs(15));
        let watchdog_pid = ready["watchdogReady"]["watchdogPid"].as_u64().unwrap() as u32;
        owner.kill().expect("kill owner");
        let _ = owner.wait();

        let wd_deadline = Instant::now() + Duration::from_secs(5);
        while is_process_alive(watchdog_pid) && Instant::now() < wd_deadline {
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(!is_process_alive(watchdog_pid));
        assert!(
            !evidence_path.exists(),
            "crashed watchdog must not leave valid evidence"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // 3. Normal completion records clean quiescence
    {
        let dir = temp_dir("normal");
        let evidence_path = dir.join("ev.json");
        let ready_path = dir.join("ready.json");
        let status = Command::new(&owner_exe)
            .arg(&watchdog_exe)
            .arg(&probe_exe)
            .arg(&evidence_path)
            .arg(&ready_path)
            .arg("--normal-exit")
            .status()
            .expect("run normal exit");
        assert!(status.success());
        let ev_deadline = Instant::now() + Duration::from_secs(5);
        while !evidence_path.exists() && Instant::now() < ev_deadline {
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(evidence_path.exists());
        let ev: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&evidence_path).unwrap()).unwrap();
        assert_eq!(ev["quiescenceProven"].as_bool(), Some(true));
        assert_eq!(ev["activeProcesses"].as_u64(), Some(0));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
