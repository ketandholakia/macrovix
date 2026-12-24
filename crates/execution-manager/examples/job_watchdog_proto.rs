//! Test-only F1-R5 Job Object Watchdog feasibility prototype.
//!
//! Receives narrowly scoped duplicated handles (`job_handle`, `owner_process_handle`)
//! via `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`, verifies owner identity (`creation_time_100ns`),
//! acknowledges readiness, monitors owner termination, calls `TerminateJobObject`,
//! queries `QueryInformationJobObject(JobObjectBasicAccountingInformation)` until
//! `active_processes == 0`, and writes verified quiescence evidence to a test evidence file.
//!
//! Not packaged or exposed in production.

#![cfg(windows)]

use std::ffi::c_void;
use std::fs::OpenOptions;
use std::io::Write;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Handle = *mut c_void;
type Bool = i32;

const FALSE: Bool = 0;
const INFINITE: u32 = 0xFFFF_FFFF;
const WAIT_OBJECT_0: u32 = 0;
const JOB_OBJECT_BASIC_ACCOUNTING_CLASS: i32 = 1;

#[repr(C)]
#[derive(Default)]
struct FileTime {
    low: u32,
    high: u32,
}

#[repr(C)]
#[derive(Default)]
struct BasicAccountingInformation {
    total_user_time: i64,
    total_kernel_time: i64,
    this_period_total_user_time: i64,
    this_period_total_kernel_time: i64,
    total_page_fault_count: u32,
    total_processes: u32,
    active_processes: u32,
    total_terminated_processes: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
    fn TerminateJobObject(job: Handle, exit_code: u32) -> Bool;
    fn QueryInformationJobObject(
        job: Handle,
        class: i32,
        info: *mut c_void,
        len: u32,
        return_len: *mut u32,
    ) -> Bool;
    fn GetProcessTimes(
        process: Handle,
        creation: *mut FileTime,
        exit: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> Bool;
    fn GetExitCodeProcess(process: Handle, exit_code: *mut u32) -> Bool;
    fn CloseHandle(handle: Handle) -> Bool;
}

struct OwnedHandle(Handle);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

fn main() {
    // Args: <job_handle_usize> <owner_handle_usize> <expected_owner_ctime> <evidence_path> [--fail-init] [--crash-before-persist] [--normal-exit-signal <path>]
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 5 {
        eprintln!("usage: job_watchdog_proto <job_h> <owner_h> <owner_ctime> <evidence_path>");
        std::process::exit(2);
    }

    let fail_init = args.iter().any(|a| a == "--fail-init");
    if fail_init {
        eprintln!("simulated watchdog init failure");
        std::process::exit(3);
    }

    let job_raw = args[1].parse::<usize>().expect("job handle") as Handle;
    let owner_raw = args[2].parse::<usize>().expect("owner handle") as Handle;
    let expected_owner_ctime = args[3].parse::<u64>().expect("owner ctime");
    let evidence_path = &args[4];
    let crash_before_persist = args.iter().any(|a| a == "--crash-before-persist");

    let job = OwnedHandle(job_raw);
    let owner = OwnedHandle(owner_raw);

    // 1. Verify actual owner process identity via GetProcessTimes (not PID-only)
    let mut ft_create = FileTime::default();
    let mut ft_exit = FileTime::default();
    let mut ft_kernel = FileTime::default();
    let mut ft_user = FileTime::default();
    if unsafe {
        GetProcessTimes(
            owner.0,
            &raw mut ft_create,
            &raw mut ft_exit,
            &raw mut ft_kernel,
            &raw mut ft_user,
        )
    } == FALSE
    {
        eprintln!("GetProcessTimes(owner) failed");
        std::process::exit(4);
    }
    let actual_ctime = (u64::from(ft_create.high) << 32) | u64::from(ft_create.low);
    if actual_ctime != expected_owner_ctime {
        eprintln!(
            "Owner creation_time_100ns mismatch: expected {expected_owner_ctime}, got {actual_ctime}"
        );
        std::process::exit(5);
    }

    // Verify Job Object is queryable before signalling readiness
    let mut acct = BasicAccountingInformation::default();
    if unsafe {
        QueryInformationJobObject(
            job.0,
            JOB_OBJECT_BASIC_ACCOUNTING_CLASS,
            (&raw mut acct).cast(),
            size_of::<BasicAccountingInformation>() as u32,
            null_mut(),
        )
    } == FALSE
    {
        eprintln!("QueryInformationJobObject failed during init");
        std::process::exit(6);
    }

    // 2. Acknowledge readiness on stdout so owner can proceed to resume worker
    println!(
        "{{\"ready\":true,\"watchdogPid\":{},\"ownerCtime\":{}}}",
        std::process::id(),
        actual_ctime
    );
    let _ = std::io::stdout().flush();

    // 3. Block waiting on the retained owner process handle
    let wait_res = unsafe { WaitForSingleObject(owner.0, INFINITE) };
    if wait_res != WAIT_OBJECT_0 {
        eprintln!("WaitForSingleObject(owner) failed: {wait_res}");
        std::process::exit(7);
    }

    let mut owner_exit_code: u32 = 0;
    unsafe {
        GetExitCodeProcess(owner.0, &raw mut owner_exit_code);
    }

    // 4. Terminate the contained Job Object (required because watchdog holds an extra handle)
    if unsafe { TerminateJobObject(job.0, 1) } == FALSE {
        eprintln!("TerminateJobObject failed");
        std::process::exit(8);
    }

    // 5. Authoritative completion barrier: poll QueryInformationJobObject until active_processes == 0
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut quiescence_proven = false;
    let mut final_active = u32::MAX;
    let mut total_spawned = 0u32;
    let mut total_terminated = 0u32;
    while Instant::now() < deadline {
        let ok = unsafe {
            QueryInformationJobObject(
                job.0,
                JOB_OBJECT_BASIC_ACCOUNTING_CLASS,
                (&raw mut acct).cast(),
                size_of::<BasicAccountingInformation>() as u32,
                null_mut(),
            )
        };
        if ok != FALSE {
            final_active = acct.active_processes;
            total_spawned = acct.total_processes;
            total_terminated = acct.total_terminated_processes;
            if acct.active_processes == 0 {
                quiescence_proven = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    if crash_before_persist {
        std::process::exit(9);
    }

    // 6. Persist verified quiescence evidence atomically
    let tmp_path = format!("{evidence_path}.tmp");
    {
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp_path)
            .expect("open temp evidence");
        let json = format!(
            "{{\"quiescenceProven\":{},\"activeProcesses\":{},\"totalProcesses\":{},\"totalTerminated\":{},\"ownerExitCode\":{},\"observedAtMs\":{},\"watchdogPid\":{}}}",
            quiescence_proven,
            final_active,
            total_spawned,
            total_terminated,
            owner_exit_code,
            now_ms(),
            std::process::id()
        );
        f.write_all(json.as_bytes()).expect("write evidence");
        f.sync_all().expect("sync evidence");
    }
    std::fs::rename(&tmp_path, evidence_path).expect("rename evidence");
    let _ = null::<u8>();
}
