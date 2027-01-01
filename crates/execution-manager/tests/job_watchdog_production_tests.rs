//! Native production-path tests for F1-R5 `ContainedWorker::spawn_verified_with_watchdog`
//! using `macrovix-job-watchdog.exe`.

#![cfg(windows)]

use macrovix_execution_manager::external_worker::{
    ContainedWorker, WatchdogConfig, WatchdogSubject, is_process_alive, sha256_hex_file,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "macrovix-wd-prod-{label}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir temp");
    dir
}

fn target_debug_dir() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.parent().unwrap().parent().unwrap();
    repo_root.join("target").join("debug")
}

#[test]
fn tampered_watchdog_sha256_is_rejected_before_worker_resume() {
    let debug_dir = target_debug_dir();
    let probe_exe = debug_dir
        .join("examples")
        .join("containment_probe_helper.exe");
    let watchdog_exe = debug_dir.join("macrovix-job-watchdog.exe");
    if !probe_exe.is_file() || !watchdog_exe.is_file() {
        panic!(
            "Build helpers first: cargo build -p macrovix-job-watchdog && cargo build -p macrovix-execution-manager --example containment_probe_helper"
        );
    }
    let dir = temp_dir("tamper");
    let db_path = dir.join("dummy.sqlite");
    std::fs::write(&db_path, b"sqlite").unwrap();
    let probe_sha = sha256_hex_file(&probe_exe).unwrap();

    let wd_cfg = WatchdogConfig {
        executable: watchdog_exe,
        expected_sha256: "0".repeat(64),
        subject: WatchdogSubject::Build {
            build_id: "bld_tamper_1".into(),
            step: "compile".into(),
        },
        containment_instance_id: "cnt_tamper_1".into(),
        db_path,
    };

    let hook_called = AtomicBool::new(false);
    let cmd = format!("\"{}\" --hold-ms 100", probe_exe.display());
    let err = ContainedWorker::spawn_verified_with_watchdog(
        &probe_exe,
        &probe_sha,
        &probe_exe,
        None,
        &cmd,
        &dir,
        8,
        256 * 1024 * 1024,
        &[],
        Some(&wd_cfg),
        |_, _, _| {
            hook_called.store(true, Ordering::SeqCst);
            Ok(())
        },
    )
    .err()
    .expect("tampered watchdog SHA-256 must fail closed");

    assert!(err.contains("SHA-256 mismatch"), "unexpected err: {err}");
    assert!(!hook_called.load(Ordering::SeqCst));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn production_watchdog_binds_before_resume_and_proves_quiescence() {
    let debug_dir = target_debug_dir();
    let probe_exe = debug_dir
        .join("examples")
        .join("containment_probe_helper.exe");
    let watchdog_exe = debug_dir.join("macrovix-job-watchdog.exe");
    if !probe_exe.is_file() || !watchdog_exe.is_file() {
        panic!(
            "Build helpers first: cargo build -p macrovix-job-watchdog && cargo build -p macrovix-execution-manager --example containment_probe_helper"
        );
    }
    let dir = temp_dir("bind");
    let db_path = dir.join("dummy.sqlite");
    std::fs::write(&db_path, b"sqlite").unwrap();
    let probe_sha = sha256_hex_file(&probe_exe).unwrap();
    let wd_sha = sha256_hex_file(&watchdog_exe).unwrap();

    let wd_cfg = WatchdogConfig {
        executable: watchdog_exe,
        expected_sha256: wd_sha,
        subject: WatchdogSubject::Build {
            build_id: "bld_bind_1".into(),
            step: "compile".into(),
        },
        containment_instance_id: "cnt_bind_1".into(),
        db_path,
    };

    let mut observed_wd_pid = 0u32;
    let cmd = format!("\"{}\" --hold-ms 50", probe_exe.display());
    let worker = ContainedWorker::spawn_verified_with_watchdog(
        &probe_exe,
        &probe_sha,
        &probe_exe,
        None,
        &cmd,
        &dir,
        8,
        256 * 1024 * 1024,
        &[],
        Some(&wd_cfg),
        |worker_pid, worker_ctime, wd_opt| {
            assert!(worker_pid > 0 && worker_ctime > 0);
            let wd = wd_opt.expect("watchdog binding must exist before resume");
            assert_eq!(wd.containment_instance_id, "cnt_bind_1");
            assert!(wd.watchdog_pid > 0 && wd.watchdog_creation_time_100ns > 0);
            assert!(is_process_alive(wd.watchdog_pid));
            observed_wd_pid = wd.watchdog_pid;
            Ok(())
        },
    )
    .expect("spawn_verified_with_watchdog succeeds");

    let cancel = AtomicBool::new(false);
    let mut outcome = worker.wait_and_collect_output(Duration::from_secs(5), &cancel);
    assert!(!outcome.watchdog_failed);
    assert!(outcome.witness.quiescence_proven);
    assert_eq!(outcome.witness.remaining_active_processes, 0);

    if let Some(wd) = outcome.watchdog_shutdown.take() {
        wd.shutdown_gracefully();
    }
    assert!(
        !is_process_alive(observed_wd_pid),
        "watchdog must exit cleanly after graceful shutdown"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_watchdog_executable_fails_closed_before_worker_resume() {
    let debug_dir = target_debug_dir();
    let probe_exe = debug_dir
        .join("examples")
        .join("containment_probe_helper.exe");
    assert!(probe_exe.is_file(), "Build containment_probe_helper first");
    let dir = temp_dir("missing");
    let db_path = dir.join("dummy.sqlite");
    std::fs::write(&db_path, b"sqlite").unwrap();
    let probe_sha = sha256_hex_file(&probe_exe).unwrap();

    let wd_cfg = WatchdogConfig {
        executable: dir.join("nonexistent-macrovix-job-watchdog.exe"),
        expected_sha256: "a".repeat(64),
        subject: WatchdogSubject::Build {
            build_id: "bld_missing_1".into(),
            step: "restore".into(),
        },
        containment_instance_id: "cnt_missing_1".into(),
        db_path,
    };

    let hook_called = AtomicBool::new(false);
    let cmd = format!("\"{}\" --hold-ms 100", probe_exe.display());
    let err = ContainedWorker::spawn_verified_with_watchdog(
        &probe_exe,
        &probe_sha,
        &probe_exe,
        None,
        &cmd,
        &dir,
        8,
        256 * 1024 * 1024,
        &[],
        Some(&wd_cfg),
        |_, _, _| {
            hook_called.store(true, Ordering::SeqCst);
            Ok(())
        },
    )
    .err()
    .expect("missing watchdog binary must fail closed");

    assert!(err.contains("missing"), "unexpected err: {err}");
    assert!(!hook_called.load(Ordering::SeqCst));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn watchdog_crash_during_execution_aborts_worker_containment() {
    let debug_dir = target_debug_dir();
    let probe_exe = debug_dir
        .join("examples")
        .join("containment_probe_helper.exe");
    let watchdog_exe = debug_dir.join("macrovix-job-watchdog.exe");
    assert!(
        probe_exe.is_file() && watchdog_exe.is_file(),
        "Build helpers first"
    );
    let dir = temp_dir("wdkill");
    let db_path = dir.join("dummy.sqlite");
    std::fs::write(&db_path, b"sqlite").unwrap();
    let probe_sha = sha256_hex_file(&probe_exe).unwrap();
    let wd_sha = sha256_hex_file(&watchdog_exe).unwrap();

    let wd_cfg = WatchdogConfig {
        executable: watchdog_exe,
        expected_sha256: wd_sha,
        subject: WatchdogSubject::Build {
            build_id: "bld_wdkill_1".into(),
            step: "compile".into(),
        },
        containment_instance_id: "cnt_wdkill_1".into(),
        db_path,
    };

    let mut observed_wd_pid = 0u32;
    let cmd = format!("\"{}\" --hold-ms 15000", probe_exe.display());
    let worker = ContainedWorker::spawn_verified_with_watchdog(
        &probe_exe,
        &probe_sha,
        &probe_exe,
        None,
        &cmd,
        &dir,
        8,
        256 * 1024 * 1024,
        &[],
        Some(&wd_cfg),
        |_, _, wd_opt| {
            observed_wd_pid = wd_opt.expect("watchdog binding").watchdog_pid;
            Ok(())
        },
    )
    .expect("spawn_verified_with_watchdog succeeds");

    let worker_pid = worker.root_pid;
    std::thread::spawn(move || {
        unsafe extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
            fn TerminateProcess(process: *mut std::ffi::c_void, exit_code: u32) -> i32;
            fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
        }
        std::thread::sleep(Duration::from_millis(150));
        unsafe {
            let h = OpenProcess(0x0001, 0, observed_wd_pid);
            if !h.is_null() {
                TerminateProcess(h, 9);
                CloseHandle(h);
            }
        }
    });

    let cancel = AtomicBool::new(false);
    let outcome = worker.wait_and_collect_output(Duration::from_secs(10), &cancel);
    assert!(
        outcome.watchdog_failed,
        "Studio must detect watchdog crash mid-execution"
    );
    assert!(outcome.witness.quiescence_proven);
    assert_eq!(outcome.witness.remaining_active_processes, 0);
    assert!(
        !is_process_alive(worker_pid),
        "Worker must be terminated when watchdog dies mid-build"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
