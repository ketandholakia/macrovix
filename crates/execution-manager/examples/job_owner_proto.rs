//! Test-only F1-R5 Build Owner feasibility prototype.
//!
//! Demonstrates:
//! 1. Creating an anonymous non-inheritable Job Object (`KILL_ON_JOB_CLOSE`, no breakaway).
//! 2. Duplicating narrowly scoped handles (`JOB_OBJECT_QUERY | JOB_OBJECT_TERMINATE` and
//!    `SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION`) into `job_watchdog_proto.exe`
//!    via `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`.
//! 3. Waiting for watchdog readiness before resuming a `CREATE_SUSPENDED` parent+child+grandchild
//!    worker inside the Job Object.
//! 4. Writing a ready file once all 3 processes (`ActiveProcesses >= 3`) are confirmed in the job.
//!
//! Not packaged or exposed in production.

#![cfg(windows)]

use std::ffi::c_void;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::FromRawHandle;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

type Handle = *mut c_void;
type Bool = i32;

const FALSE: Bool = 0;
const TRUE: Bool = 1;
const JOB_OBJECT_BASIC_ACCOUNTING_CLASS: i32 = 1;
const JOB_OBJECT_EXTENDED_LIMIT_CLASS: i32 = 9;
const JOB_OBJECT_LIMIT_ACTIVE_PROCESS: u32 = 0x0000_0008;
const JOB_OBJECT_LIMIT_JOB_MEMORY: u32 = 0x0000_0200;
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
const JOB_OBJECT_QUERY: u32 = 0x0004;
const JOB_OBJECT_TERMINATE: u32 = 0x0008;
const SYNCHRONIZE: u32 = 0x0010_0000;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const PROC_THREAD_ATTRIBUTE_HANDLE_LIST: usize = 0x0002_0002;
const PROC_THREAD_ATTRIBUTE_JOB_LIST: usize = 0x0002_000d;
const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
const CREATE_SUSPENDED: u32 = 0x0000_0004;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const STARTF_USESTDHANDLES: u32 = 0x0000_0100;
const HANDLE_FLAG_INHERIT: u32 = 0x0000_0001;

#[repr(C)]
struct SecurityAttributes {
    length: u32,
    security_descriptor: *mut c_void,
    inherit_handle: Bool,
}

#[repr(C)]
#[derive(Default)]
struct BasicLimitInformation {
    per_process_user_time_limit: i64,
    per_job_user_time_limit: i64,
    limit_flags: u32,
    minimum_working_set_size: usize,
    maximum_working_set_size: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[repr(C)]
#[derive(Default)]
struct IoCounters {
    read_operation_count: u64,
    write_operation_count: u64,
    other_operation_count: u64,
    read_transfer_count: u64,
    write_transfer_count: u64,
    other_transfer_count: u64,
}

#[repr(C)]
#[derive(Default)]
struct ExtendedLimitInformation {
    basic_limit_information: BasicLimitInformation,
    io_info: IoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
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

#[repr(C)]
#[derive(Default)]
struct FileTime {
    low: u32,
    high: u32,
}

#[repr(C)]
struct StartupInfoW {
    cb: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    x: u32,
    y: u32,
    x_size: u32,
    y_size: u32,
    x_count_chars: u32,
    y_count_chars: u32,
    fill_attribute: u32,
    flags: u32,
    show_window: u16,
    cb_reserved2: u16,
    lp_reserved2: *mut u8,
    std_input: Handle,
    std_output: Handle,
    std_error: Handle,
}

#[repr(C)]
struct StartupInfoExW {
    startup_info: StartupInfoW,
    attribute_list: *mut c_void,
}

#[repr(C)]
#[derive(Default)]
struct ProcessInformation {
    process: Handle,
    thread: Handle,
    process_id: u32,
    thread_id: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> Handle;
    fn DuplicateHandle(
        src_proc: Handle,
        src_handle: Handle,
        dst_proc: Handle,
        dst_handle: *mut Handle,
        desired_access: u32,
        inherit_handle: Bool,
        options: u32,
    ) -> Bool;
    fn CreateJobObjectW(attributes: *const SecurityAttributes, name: *const u16) -> Handle;
    fn SetInformationJobObject(job: Handle, class: i32, info: *const c_void, len: u32) -> Bool;
    fn QueryInformationJobObject(
        job: Handle,
        class: i32,
        info: *mut c_void,
        len: u32,
        return_len: *mut u32,
    ) -> Bool;
    fn TerminateJobObject(job: Handle, exit_code: u32) -> Bool;
    fn CreatePipe(
        read_pipe: *mut Handle,
        write_pipe: *mut Handle,
        attributes: *const SecurityAttributes,
        size: u32,
    ) -> Bool;
    fn SetHandleInformation(obj: Handle, mask: u32, flags: u32) -> Bool;
    fn InitializeProcThreadAttributeList(
        list: *mut c_void,
        count: u32,
        flags: u32,
        size: *mut usize,
    ) -> Bool;
    fn UpdateProcThreadAttribute(
        list: *mut c_void,
        flags: u32,
        attribute: usize,
        value: *const c_void,
        size: usize,
        prev_value: *mut c_void,
        return_size: *mut usize,
    ) -> Bool;
    fn DeleteProcThreadAttributeList(list: *mut c_void);
    fn CreateProcessW(
        app_name: *const u16,
        cmd_line: *mut u16,
        proc_attrs: *const SecurityAttributes,
        thread_attrs: *const SecurityAttributes,
        inherit_handles: Bool,
        creation_flags: u32,
        environment: *const c_void,
        current_dir: *const u16,
        startup_info: *const StartupInfoExW,
        process_info: *mut ProcessInformation,
    ) -> Bool;
    fn GetProcessTimes(
        process: Handle,
        creation: *mut FileTime,
        exit: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> Bool;
    fn ResumeThread(thread: Handle) -> u32;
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

fn to_wide_null(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn main() {
    // Args: <watchdog_exe> <probe_exe> <evidence_path> <owner_ready_path> [--fail-watchdog-init] [--crash-watchdog-before-persist] [--normal-exit]
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 5 {
        eprintln!(
            "usage: job_owner_proto <watchdog_exe> <probe_exe> <evidence_path> <owner_ready_path>"
        );
        std::process::exit(2);
    }
    let watchdog_exe = PathBuf::from(&args[1]);
    let probe_exe = PathBuf::from(&args[2]);
    let evidence_path = &args[3];
    let owner_ready_path = &args[4];
    let fail_watchdog_init = args.iter().any(|a| a == "--fail-watchdog-init");
    let crash_watchdog_before_persist = args.iter().any(|a| a == "--crash-watchdog-before-persist");
    let normal_exit = args.iter().any(|a| a == "--normal-exit");

    // 1. Create anonymous non-inheritable Job Object
    let job_raw = unsafe { CreateJobObjectW(null(), null()) };
    assert!(!job_raw.is_null(), "CreateJobObjectW failed");
    let job = OwnedHandle(job_raw);
    unsafe {
        SetHandleInformation(job.0, HANDLE_FLAG_INHERIT, 0);
    }
    let mut ext_limits = ExtendedLimitInformation::default();
    ext_limits.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_JOB_MEMORY;
    ext_limits.basic_limit_information.active_process_limit = 16;
    ext_limits.job_memory_limit = 256 * 1024 * 1024;
    assert_ne!(
        unsafe {
            SetInformationJobObject(
                job.0,
                JOB_OBJECT_EXTENDED_LIMIT_CLASS,
                (&raw const ext_limits).cast(),
                size_of::<ExtendedLimitInformation>() as u32,
            )
        },
        FALSE
    );

    // 2. Duplicate narrowly scoped inheritable handles for the watchdog only
    let cur_proc = unsafe { GetCurrentProcess() };
    let mut ft_create = FileTime::default();
    let mut ft_exit = FileTime::default();
    let mut ft_kernel = FileTime::default();
    let mut ft_user = FileTime::default();
    unsafe {
        GetProcessTimes(
            cur_proc,
            &raw mut ft_create,
            &raw mut ft_exit,
            &raw mut ft_kernel,
            &raw mut ft_user,
        );
    }
    let owner_ctime = (u64::from(ft_create.high) << 32) | u64::from(ft_create.low);

    let mut dup_job: Handle = null_mut();
    let mut dup_owner: Handle = null_mut();
    assert_ne!(
        unsafe {
            DuplicateHandle(
                cur_proc,
                job.0,
                cur_proc,
                &raw mut dup_job,
                JOB_OBJECT_QUERY | JOB_OBJECT_TERMINATE,
                TRUE,
                0,
            )
        },
        FALSE
    );
    assert_ne!(
        unsafe {
            DuplicateHandle(
                cur_proc,
                cur_proc,
                cur_proc,
                &raw mut dup_owner,
                SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                TRUE,
                0,
            )
        },
        FALSE
    );
    let dup_job_h = OwnedHandle(dup_job);
    let dup_owner_h = OwnedHandle(dup_owner);

    let sa_inherit = SecurityAttributes {
        length: size_of::<SecurityAttributes>() as u32,
        security_descriptor: null_mut(),
        inherit_handle: TRUE,
    };
    let (mut out_r, mut out_w) = (null_mut(), null_mut());
    assert_ne!(
        unsafe { CreatePipe(&raw mut out_r, &raw mut out_w, &raw const sa_inherit, 0) },
        FALSE
    );
    let out_read = OwnedHandle(out_r);
    let out_write = OwnedHandle(out_w);
    unsafe {
        SetHandleInformation(out_read.0, HANDLE_FLAG_INHERIT, 0);
    }

    let mut attr_size: usize = 0;
    unsafe {
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &raw mut attr_size);
    }
    let mut attr_buf = vec![0u8; attr_size];
    let attr_ptr = attr_buf.as_mut_ptr().cast::<c_void>();
    assert_ne!(
        unsafe { InitializeProcThreadAttributeList(attr_ptr, 1, 0, &raw mut attr_size) },
        FALSE
    );
    let inherit_list = [dup_job_h.0, dup_owner_h.0, out_write.0];
    assert_ne!(
        unsafe {
            UpdateProcThreadAttribute(
                attr_ptr,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                inherit_list.as_ptr().cast(),
                size_of_val(&inherit_list),
                null_mut(),
                null_mut(),
            )
        },
        FALSE
    );

    let mut si_wd = StartupInfoExW {
        startup_info: StartupInfoW {
            cb: size_of::<StartupInfoExW>() as u32,
            reserved: null_mut(),
            desktop: null_mut(),
            title: null_mut(),
            x: 0,
            y: 0,
            x_size: 0,
            y_size: 0,
            x_count_chars: 0,
            y_count_chars: 0,
            fill_attribute: 0,
            flags: STARTF_USESTDHANDLES,
            show_window: 0,
            cb_reserved2: 0,
            lp_reserved2: null_mut(),
            std_input: null_mut(),
            std_output: out_write.0,
            std_error: null_mut(),
        },
        attribute_list: attr_ptr,
    };

    let mut wd_cmd = format!(
        "\"{}\" {} {} {} \"{}\"",
        watchdog_exe.display(),
        dup_job_h.0 as usize,
        dup_owner_h.0 as usize,
        owner_ctime,
        evidence_path
    );
    if fail_watchdog_init {
        wd_cmd.push_str(" --fail-init");
    }
    if crash_watchdog_before_persist {
        wd_cmd.push_str(" --crash-before-persist");
    }

    let wd_app_w = to_wide_null(&watchdog_exe.to_string_lossy());
    let mut wd_cmd_w = to_wide_null(&wd_cmd);
    let mut pi_wd = ProcessInformation::default();
    let wd_ok = unsafe {
        CreateProcessW(
            wd_app_w.as_ptr(),
            wd_cmd_w.as_mut_ptr(),
            null(),
            null(),
            TRUE,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW,
            null(),
            null(),
            &raw mut si_wd,
            &raw mut pi_wd,
        )
    };
    unsafe {
        DeleteProcThreadAttributeList(attr_ptr);
    }
    assert_ne!(wd_ok, FALSE, "CreateProcessW(watchdog) failed");
    let _wd_proc = OwnedHandle(pi_wd.process);
    let _wd_thread = OwnedHandle(pi_wd.thread);
    drop(out_write);
    drop(dup_job_h);
    drop(dup_owner_h);

    // 3. Wait for watchdog readiness BEFORE spawning/resuming worker (fail closed if init fails)
    let stdout_file = unsafe { File::from_raw_handle(out_read.0) };
    std::mem::forget(out_read);
    let mut reader = BufReader::new(stdout_file);
    let mut ready_line = String::new();
    let n = reader.read_line(&mut ready_line).unwrap_or(0);
    if n == 0 || !ready_line.contains("\"ready\":true") {
        eprintln!("Watchdog failed readiness before worker execution; aborting fail-closed.");
        std::process::exit(10);
    }

    // 4. Spawn parent+child+grandchild probe suspended inside the Job Object, then resume
    let probe_ready = format!("{owner_ready_path}.probe");
    let mut attr2_size: usize = 0;
    unsafe {
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &raw mut attr2_size);
    }
    let mut attr2_buf = vec![0u8; attr2_size];
    let attr2_ptr = attr2_buf.as_mut_ptr().cast::<c_void>();
    assert_ne!(
        unsafe { InitializeProcThreadAttributeList(attr2_ptr, 1, 0, &raw mut attr2_size) },
        FALSE
    );
    let jobs = [job.0];
    assert_ne!(
        unsafe {
            UpdateProcThreadAttribute(
                attr2_ptr,
                0,
                PROC_THREAD_ATTRIBUTE_JOB_LIST,
                jobs.as_ptr().cast(),
                size_of::<Handle>(),
                null_mut(),
                null_mut(),
            )
        },
        FALSE
    );
    let mut si_probe = StartupInfoExW {
        startup_info: StartupInfoW {
            cb: size_of::<StartupInfoExW>() as u32,
            reserved: null_mut(),
            desktop: null_mut(),
            title: null_mut(),
            x: 0,
            y: 0,
            x_size: 0,
            y_size: 0,
            x_count_chars: 0,
            y_count_chars: 0,
            fill_attribute: 0,
            flags: 0,
            show_window: 0,
            cb_reserved2: 0,
            lp_reserved2: null_mut(),
            std_input: null_mut(),
            std_output: null_mut(),
            std_error: null_mut(),
        },
        attribute_list: attr2_ptr,
    };
    let probe_cmd = format!("\"{}\" \"{}\"", probe_exe.display(), probe_ready);
    let probe_app_w = to_wide_null(&probe_exe.to_string_lossy());
    let mut probe_cmd_w = to_wide_null(&probe_cmd);
    let mut pi_probe = ProcessInformation::default();
    let probe_ok = unsafe {
        CreateProcessW(
            probe_app_w.as_ptr(),
            probe_cmd_w.as_mut_ptr(),
            null(),
            null(),
            FALSE,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW | CREATE_SUSPENDED,
            null(),
            null(),
            &raw mut si_probe,
            &raw mut pi_probe,
        )
    };
    unsafe {
        DeleteProcThreadAttributeList(attr2_ptr);
    }
    assert_ne!(probe_ok, FALSE, "CreateProcessW(probe) failed");
    let _probe_proc = OwnedHandle(pi_probe.process);
    let probe_thread = OwnedHandle(pi_probe.thread);
    unsafe {
        ResumeThread(probe_thread.0);
    }

    // 5. Wait until parent, child, and grandchild are all active in Job Object (ActiveProcesses >= 3)
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut acct = BasicAccountingInformation::default();
    let grandchild_file = format!("{probe_ready}.grandchild");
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
        if ok != FALSE
            && acct.active_processes >= 3
            && std::path::Path::new(&probe_ready).exists()
            && std::path::Path::new(&grandchild_file).exists()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        acct.active_processes >= 3,
        "Expected >=3 active processes in job, got {}",
        acct.active_processes
    );

    let gpid: u32 = std::fs::read_to_string(&grandchild_file)
        .unwrap_or_default()
        .trim()
        .parse()
        .unwrap_or(0);
    let parent_json = std::fs::read_to_string(&probe_ready).unwrap_or_default();
    // Publish atomically (sibling temporary file + rename) so the parent test can never
    // read an empty or partially written readiness file.
    let mut staged_ready = std::path::Path::new(owner_ready_path)
        .as_os_str()
        .to_os_string();
    staged_ready.push(format!(".{}.tmp", std::process::id()));
    std::fs::write(
        &staged_ready,
        format!(
            "{{\"watchdogReady\":{},\"activeProcesses\":{},\"grandchildPid\":{},\"probe\":{}}}",
            ready_line.trim(),
            acct.active_processes,
            gpid,
            parent_json.trim()
        ),
    )
    .expect("write staged owner ready");
    std::fs::rename(&staged_ready, owner_ready_path).expect("publish owner ready");

    if normal_exit {
        unsafe {
            TerminateJobObject(job.0, 0);
        }
        return;
    }

    // Hold until test abruptly terminates this owner process
    std::thread::sleep(Duration::from_secs(30));
}
