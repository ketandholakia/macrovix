//! T5-05 synthetic process-containment prototype (Windows only).
//!
//! Uses `STARTUPINFOEXW` with `PROC_THREAD_ATTRIBUTE_JOB_LIST` and
//! `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` so the child process enters the
//! non-inheritable Job Object atomically at `CreateProcessW` time (zero
//! suspended-child containment gap).
//!
//! IMPORTANT: Process containment is NOT a security sandbox for untrusted code.

#![cfg(windows)]

use std::ffi::c_void;
use std::fs::File;
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::FromRawHandle;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

type Handle = *mut c_void;
type Bool = i32;

const FALSE: Bool = 0;
const TRUE: Bool = 1;
const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
const JOB_OBJECT_BASIC_ACCOUNTING_CLASS: i32 = 1;
const JOB_OBJECT_EXTENDED_LIMIT_CLASS: i32 = 9;
const JOB_OBJECT_LIMIT_ACTIVE_PROCESS: u32 = 0x0000_0008;
const JOB_OBJECT_LIMIT_JOB_MEMORY: u32 = 0x0000_0200;
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
const PROC_THREAD_ATTRIBUTE_HANDLE_LIST: usize = 0x0002_0002;
const PROC_THREAD_ATTRIBUTE_JOB_LIST: usize = 0x0002_000d;
const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const STARTF_USESTDHANDLES: u32 = 0x0000_0100;
const HANDLE_FLAG_INHERIT: u32 = 0x0000_0001;
const WAIT_OBJECT_0: u32 = 0;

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
    fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
    fn GetExitCodeProcess(process: Handle, exit_code: *mut u32) -> Bool;
    fn GetProcessTimes(
        process: Handle,
        creation: *mut FileTime,
        exit: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> Bool;
    fn CloseHandle(handle: Handle) -> Bool;
}

struct OwnedHandle(Handle);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct ContainmentRunReport {
    pub root_pid: u32,
    pub creation_time_100ns: u64,
    pub exit_code: u32,
    pub timed_out: bool,
    pub stdout_bounded: String,
    pub stderr_bounded: String,
    pub total_processes_spawned: u32,
    pub remaining_active_processes: u32,
}

fn to_wide_null(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Run an owned synthetic command inside a creation-time Job Object with
/// restricted handle inheritance, bounded stdio capture, and verified
/// descendant quiescence.
pub fn run_synthetic_contained(
    executable: &Path,
    command_line: &str,
    timeout: Duration,
    max_output_bytes: usize,
    max_processes: u32,
    job_memory_bytes: usize,
) -> Result<ContainmentRunReport, String> {
    let job_raw = unsafe { CreateJobObjectW(null(), null()) };
    if job_raw.is_null() {
        return Err("CreateJobObjectW failed".into());
    }
    let job = OwnedHandle(job_raw);
    unsafe {
        SetHandleInformation(job.0, HANDLE_FLAG_INHERIT, 0);
    }

    let mut ext_limits = ExtendedLimitInformation::default();
    ext_limits.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_JOB_MEMORY;
    ext_limits.basic_limit_information.active_process_limit = max_processes.max(1);
    ext_limits.job_memory_limit = job_memory_bytes;
    let set_ok = unsafe {
        SetInformationJobObject(
            job.0,
            JOB_OBJECT_EXTENDED_LIMIT_CLASS,
            (&raw const ext_limits).cast(),
            size_of::<ExtendedLimitInformation>() as u32,
        )
    };
    if set_ok == FALSE {
        return Err("SetInformationJobObject failed".into());
    }

    let sa_inherit = SecurityAttributes {
        length: size_of::<SecurityAttributes>() as u32,
        security_descriptor: null_mut(),
        inherit_handle: TRUE,
    };
    let (mut out_r, mut out_w) = (null_mut(), null_mut());
    let (mut err_r, mut err_w) = (null_mut(), null_mut());
    if unsafe { CreatePipe(&raw mut out_r, &raw mut out_w, &raw const sa_inherit, 0) } == FALSE
        || unsafe { CreatePipe(&raw mut err_r, &raw mut err_w, &raw const sa_inherit, 0) } == FALSE
    {
        return Err("CreatePipe failed".into());
    }
    let out_read = OwnedHandle(out_r);
    let out_write = OwnedHandle(out_w);
    let err_read = OwnedHandle(err_r);
    let err_write = OwnedHandle(err_w);
    unsafe {
        SetHandleInformation(out_read.0, HANDLE_FLAG_INHERIT, 0);
        SetHandleInformation(err_read.0, HANDLE_FLAG_INHERIT, 0);
    }

    let mut attr_size: usize = 0;
    unsafe {
        InitializeProcThreadAttributeList(null_mut(), 2, 0, &raw mut attr_size);
    }
    let mut attr_buf = vec![0u8; attr_size];
    let attr_ptr = attr_buf.as_mut_ptr().cast::<c_void>();
    if unsafe { InitializeProcThreadAttributeList(attr_ptr, 2, 0, &raw mut attr_size) } == FALSE {
        return Err("InitializeProcThreadAttributeList failed".into());
    }

    struct AttrGuard(*mut c_void);
    impl Drop for AttrGuard {
        fn drop(&mut self) {
            unsafe {
                DeleteProcThreadAttributeList(self.0);
            }
        }
    }
    let _attr_guard = AttrGuard(attr_ptr);

    let job_handles = [job.0];
    let inherit_handles = [out_write.0, err_write.0];
    if unsafe {
        UpdateProcThreadAttribute(
            attr_ptr,
            0,
            PROC_THREAD_ATTRIBUTE_JOB_LIST,
            job_handles.as_ptr().cast(),
            size_of::<Handle>(),
            null_mut(),
            null_mut(),
        )
    } == FALSE
        || unsafe {
            UpdateProcThreadAttribute(
                attr_ptr,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                inherit_handles.as_ptr().cast(),
                size_of_val(&inherit_handles),
                null_mut(),
                null_mut(),
            )
        } == FALSE
    {
        return Err("UpdateProcThreadAttribute failed".into());
    }

    let mut si = StartupInfoExW {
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
            std_input: INVALID_HANDLE_VALUE,
            std_output: out_write.0,
            std_error: err_write.0,
        },
        attribute_list: attr_ptr,
    };

    let app_w = to_wide_null(&executable.to_string_lossy());
    let mut cmd_w = to_wide_null(command_line);
    // Minimal sanitized environment block (UTF-16 double-NUL terminated)
    let env_block: Vec<u16> = to_wide_null("MACROVIX_CONTAINED=1")
        .into_iter()
        .chain(std::iter::once(0))
        .collect();
    let mut pi = ProcessInformation::default();

    let created = unsafe {
        CreateProcessW(
            app_w.as_ptr(),
            cmd_w.as_mut_ptr(),
            null(),
            null(),
            TRUE,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
            env_block.as_ptr().cast(),
            null(),
            &raw mut si,
            &raw mut pi,
        )
    };
    if created == FALSE {
        return Err("CreateProcessW failed".into());
    }
    let proc_h = OwnedHandle(pi.process);
    let _thread_h = OwnedHandle(pi.thread);
    drop(out_write);
    drop(err_write);

    let mut ft_create = FileTime::default();
    let mut ft_exit = FileTime::default();
    let mut ft_kernel = FileTime::default();
    let mut ft_user = FileTime::default();
    unsafe {
        GetProcessTimes(
            proc_h.0,
            &raw mut ft_create,
            &raw mut ft_exit,
            &raw mut ft_kernel,
            &raw mut ft_user,
        );
    }
    let creation_time_100ns = (u64::from(ft_create.high) << 32) | u64::from(ft_create.low);

    let wait_ms = timeout.as_millis().min(300_000) as u32;
    let wait_res = unsafe { WaitForSingleObject(proc_h.0, wait_ms) };
    let timed_out = wait_res != WAIT_OBJECT_0;
    if timed_out {
        unsafe {
            TerminateJobObject(job.0, 137);
        }
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let mut acct = BasicAccountingInformation::default();
        let ok = unsafe {
            QueryInformationJobObject(
                job.0,
                JOB_OBJECT_BASIC_ACCOUNTING_CLASS,
                (&raw mut acct).cast(),
                size_of::<BasicAccountingInformation>() as u32,
                null_mut(),
            )
        };
        if ok != FALSE && acct.active_processes == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let mut exit_code: u32 = 0;
    unsafe {
        GetExitCodeProcess(proc_h.0, &raw mut exit_code);
    }

    let mut acct = BasicAccountingInformation::default();
    unsafe {
        QueryInformationJobObject(
            job.0,
            JOB_OBJECT_BASIC_ACCOUNTING_CLASS,
            (&raw mut acct).cast(),
            size_of::<BasicAccountingInformation>() as u32,
            null_mut(),
        );
    }

    let mut out_file = unsafe { File::from_raw_handle(out_read.0) };
    let mut err_file = unsafe { File::from_raw_handle(err_read.0) };
    std::mem::forget(out_read);
    std::mem::forget(err_read);

    let mut out_buf = vec![0u8; max_output_bytes.min(64 * 1024)];
    let mut err_buf = vec![0u8; max_output_bytes.min(64 * 1024)];
    let out_n = out_file.read(&mut out_buf).unwrap_or(0);
    let err_n = err_file.read(&mut err_buf).unwrap_or(0);

    Ok(ContainmentRunReport {
        root_pid: pi.process_id,
        creation_time_100ns,
        exit_code,
        timed_out,
        stdout_bounded: String::from_utf8_lossy(&out_buf[..out_n]).into_owned(),
        stderr_bounded: String::from_utf8_lossy(&err_buf[..err_n]).into_owned(),
        total_processes_spawned: acct.total_processes,
        remaining_active_processes: acct.active_processes,
    })
}
