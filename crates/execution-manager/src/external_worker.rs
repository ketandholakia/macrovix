//! T5-05 synthetic external worker protocol & creation-time Job Object containment (Windows only).
//!
//! Strictly for reviewed synthetic worker fixtures (`.NET` and `Node.js`).
//! Does NOT allow arbitrary user scripts, network listeners, or debugger adapters.
//! Workers receive an allowlisted environment only (`SystemRoot`, `DOTNET_*`,
//! `MACROVIX_WORKER_CONTAINED`, and the parent's `PROCESSOR_ARCHITECTURE`).

#![cfg(windows)]

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::FromRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const EXPECTED_DOTNET_EXE: &str = r"C:\Program Files\dotnet\dotnet.exe";
pub const EXPECTED_DOTNET_SHA256: &str =
    "0A1B7CA731245DE1F267A9C3C4D1EF8705E0821923FCDD6E0D61C31132F51240";
pub const EXPECTED_NODE_EXE: &str = r"C:\Program Files\nodejs\node.exe";
pub const EXPECTED_NODE_SHA256: &str =
    "F5109DC868EC38703AD8F305E0ACEECE717CB60D4889873F434017AF4E96CCCB";
pub const MAX_WORKER_FRAME_BYTES: usize = 65_536;
pub const MAX_STDIO_CAPTURE_BYTES: usize = 8_192;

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
const CREATE_SUSPENDED: u32 = 0x0000_0004;
const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const STARTF_USESTDHANDLES: u32 = 0x0000_0100;
const HANDLE_FLAG_INHERIT: u32 = 0x0000_0001;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const SYNCHRONIZE: u32 = 0x0010_0000;
const STILL_ACTIVE: u32 = 259;
const WAIT_OBJECT_0: u32 = 0;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_INVALID_PARAMETER: u32 = 87;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
const JOB_OBJECT_QUERY: u32 = 0x0004;
const JOB_OBJECT_TERMINATE: u32 = 0x0008;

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
    fn OpenProcess(access: u32, inherit_handle: Bool, pid: u32) -> Handle;
    fn GetLastError() -> u32;
    fn GetExitCodeProcess(process: Handle, exit_code: *mut u32) -> Bool;
    fn GetProcessTimes(
        process: Handle,
        creation: *mut FileTime,
        exit: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> Bool;
    fn ResumeThread(thread: Handle) -> u32;
    fn DuplicateHandle(
        source_process: Handle,
        source_handle: Handle,
        target_process: Handle,
        target_handle: *mut Handle,
        desired_access: u32,
        inherit_handle: Bool,
        options: u32,
    ) -> Bool;
    fn GetCurrentProcess() -> Handle;
    fn GetCurrentProcessId() -> u32;
    fn TerminateProcess(process: Handle, exit_code: u32) -> Bool;
    fn CloseHandle(handle: Handle) -> Bool;
}

#[derive(Debug)]
struct OwnedHandle(Handle);
unsafe impl Send for OwnedHandle {}
unsafe impl Sync for OwnedHandle {}
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// Thread-safe handle duplicating `JOB_OBJECT_TERMINATE | JOB_OBJECT_QUERY` on a
/// `ContainedWorker`'s Job Object so async deadline watchers can forcibly terminate
/// a stalled worker tree and unblock synchronous pipe reads.
#[derive(Debug, Clone)]
pub struct JobTerminationHandle {
    job: std::sync::Arc<OwnedHandle>,
}

impl JobTerminationHandle {
    pub fn terminate(&self, exit_code: u32) -> bool {
        unsafe { TerminateJobObject(self.job.0, exit_code) != FALSE }
    }

    pub fn active_processes(&self) -> Result<u32, String> {
        let mut acct = BasicAccountingInformation::default();
        let ok = unsafe {
            QueryInformationJobObject(
                self.job.0,
                JOB_OBJECT_BASIC_ACCOUNTING_CLASS,
                (&raw mut acct).cast(),
                size_of::<BasicAccountingInformation>() as u32,
                null_mut(),
            )
        };
        if ok == FALSE {
            return Err("QueryInformationJobObject failed.".into());
        }
        Ok(acct.active_processes)
    }
}

pub fn sha256_hex_file(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    Ok(sha256_hex_bytes(&bytes))
}

pub fn sha256_hex_bytes(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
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
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    h.iter().map(|v| format!("{v:08X}")).collect()
}

fn to_wide_null(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// The workload identity the watchdog binds its quiescence evidence to.
/// Build sessions persist to `build_*` tables; debug sessions to `debug_*` tables.
#[derive(Debug, Clone)]
pub enum WatchdogSubject {
    Build { build_id: String, step: String },
    Debug { session_id: String },
}

#[derive(Debug, Clone)]
pub struct WatchdogConfig {
    pub executable: PathBuf,
    pub expected_sha256: String,
    pub subject: WatchdogSubject,
    pub containment_instance_id: String,
    pub db_path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct WatchdogBinding {
    pub containment_instance_id: String,
    pub owner_pid: u32,
    pub owner_creation_time_100ns: u64,
    pub watchdog_pid: u32,
    pub watchdog_creation_time_100ns: u64,
}

#[derive(Debug)]
pub struct WatchdogChild {
    process: OwnedHandle,
    stdin_write: Option<File>,
    pub binding: WatchdogBinding,
}

impl WatchdogChild {
    pub fn is_alive(&self) -> bool {
        let mut code = 0u32;
        unsafe {
            GetExitCodeProcess(self.process.0, &raw mut code) != FALSE && code == STILL_ACTIVE
        }
    }

    pub fn shutdown_gracefully(mut self) {
        self.shutdown_inner(Duration::from_secs(2));
    }

    fn shutdown_inner(&mut self, wait: Duration) {
        if let Some(mut stdin) = self.stdin_write.take() {
            let _ = stdin.write_all(b"{\"shutdown\":true}\n");
            let _ = stdin.flush();
        }
        let wait_ms = wait.as_millis().min(5_000) as u32;
        if unsafe { WaitForSingleObject(self.process.0, wait_ms) } != WAIT_OBJECT_0 {
            unsafe {
                TerminateProcess(self.process.0, 1);
                WaitForSingleObject(self.process.0, 500);
            }
        }
    }
}

impl Drop for WatchdogChild {
    fn drop(&mut self) {
        if self.stdin_write.is_some() {
            self.shutdown_inner(Duration::from_millis(500));
        }
    }
}

#[derive(serde::Deserialize)]
struct WatchdogReadyAck {
    ready: bool,
    watchdog_pid: u32,
    watchdog_creation_time_100ns: u64,
    containment_instance_id: String,
}

fn verify_and_lock_exe_inner(
    path: &Path,
    expected_sha256: &str,
    label: &str,
    reject_hard_links: bool,
) -> Result<File, String> {
    if expected_sha256.len() != 64 || !expected_sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "{label} expected_sha256 must be a valid 64-hex-char digest."
        ));
    }
    if !path.is_absolute() {
        return Err(format!("{label} path must be absolute (no PATH lookup)."));
    }
    crate::runtime_consent::reject_reparse_ancestors(path)
        .map_err(|_| format!("{label} must not traverse a reparse point or symlink."))?;
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("{label} missing ({}): {e}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!("{label} must be a regular non-symlink file."));
    }
    if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err(format!("{label} must not be a reparse point."));
    }
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(path)
        .map_err(|e| format!("Failed to lock {label} {}: {e}", path.display()))?;
    if reject_hard_links {
        crate::runtime_consent::reject_hard_links(path)
            .map_err(|_| format!("{label} must not be hard-linked or unreadable."))?;
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|e| format!("Failed to read {label}: {e}"))?;
    let actual_sha = sha256_hex_bytes(&bytes);
    if !actual_sha.eq_ignore_ascii_case(expected_sha256) {
        return Err(format!(
            "{label} SHA-256 mismatch for {}: expected {expected_sha256}, got {actual_sha}",
            path.display()
        ));
    }
    Ok(file)
}

/// Verify an executable path (absolute, non-reparse, non-hard-linked, matching SHA-256)
/// while holding a `FILE_SHARE_READ` handle lock across verification and process launch.
pub fn verify_and_lock_exe(
    path: &Path,
    expected_sha256: &str,
    label: &str,
) -> Result<File, String> {
    verify_and_lock_exe_inner(path, expected_sha256, label, true)
}

fn verify_and_lock_watchdog_exe(path: &Path, expected_sha256: &str) -> Result<File, String> {
    verify_and_lock_exe(path, expected_sha256, "Watchdog executable")
}

fn process_creation_time_of(handle: Handle) -> Result<u64, String> {
    let mut ft_create = FileTime::default();
    let mut ft_exit = FileTime::default();
    let mut ft_kernel = FileTime::default();
    let mut ft_user = FileTime::default();
    if unsafe {
        GetProcessTimes(
            handle,
            &raw mut ft_create,
            &raw mut ft_exit,
            &raw mut ft_kernel,
            &raw mut ft_user,
        )
    } == FALSE
    {
        return Err("GetProcessTimes failed".into());
    }
    Ok((u64::from(ft_create.high) << 32) | u64::from(ft_create.low))
}

fn spawn_watchdog(job_handle: Handle, config: &WatchdogConfig) -> Result<WatchdogChild, String> {
    let _exe_lock = verify_and_lock_watchdog_exe(&config.executable, &config.expected_sha256)?;

    let current_proc = unsafe { GetCurrentProcess() };
    let owner_pid = unsafe { GetCurrentProcessId() };
    let owner_creation_time_100ns = process_creation_time_of(current_proc)?;

    let mut dup_job_raw = null_mut();
    if unsafe {
        DuplicateHandle(
            current_proc,
            job_handle,
            current_proc,
            &raw mut dup_job_raw,
            JOB_OBJECT_QUERY | JOB_OBJECT_TERMINATE,
            TRUE,
            0,
        )
    } == FALSE
    {
        return Err("DuplicateHandle(job) for watchdog failed.".into());
    }
    let dup_job = OwnedHandle(dup_job_raw);

    let mut dup_owner_raw = null_mut();
    if unsafe {
        DuplicateHandle(
            current_proc,
            current_proc,
            current_proc,
            &raw mut dup_owner_raw,
            SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            TRUE,
            0,
        )
    } == FALSE
    {
        return Err("DuplicateHandle(owner) for watchdog failed.".into());
    }
    let dup_owner = OwnedHandle(dup_owner_raw);

    let sa_inherit = SecurityAttributes {
        length: size_of::<SecurityAttributes>() as u32,
        security_descriptor: null_mut(),
        inherit_handle: TRUE,
    };
    let (mut in_r, mut in_w) = (null_mut(), null_mut());
    let (mut out_r, mut out_w) = (null_mut(), null_mut());
    let (mut err_r, mut err_w) = (null_mut(), null_mut());
    if unsafe { CreatePipe(&raw mut in_r, &raw mut in_w, &raw const sa_inherit, 0) } == FALSE
        || unsafe { CreatePipe(&raw mut out_r, &raw mut out_w, &raw const sa_inherit, 0) } == FALSE
        || unsafe { CreatePipe(&raw mut err_r, &raw mut err_w, &raw const sa_inherit, 0) } == FALSE
    {
        return Err("CreatePipe for watchdog failed.".into());
    }
    let in_read = OwnedHandle(in_r);
    let in_write = OwnedHandle(in_w);
    let out_read = OwnedHandle(out_r);
    let out_write = OwnedHandle(out_w);
    let err_read = OwnedHandle(err_r);
    let err_write = OwnedHandle(err_w);
    unsafe {
        SetHandleInformation(in_write.0, HANDLE_FLAG_INHERIT, 0);
        SetHandleInformation(out_read.0, HANDLE_FLAG_INHERIT, 0);
        SetHandleInformation(err_read.0, HANDLE_FLAG_INHERIT, 0);
    }

    let mut attr_size: usize = 0;
    unsafe {
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &raw mut attr_size);
    }
    let mut attr_buf = vec![0u8; attr_size];
    let attr_ptr = attr_buf.as_mut_ptr().cast::<c_void>();
    if unsafe { InitializeProcThreadAttributeList(attr_ptr, 1, 0, &raw mut attr_size) } == FALSE {
        return Err("InitializeProcThreadAttributeList for watchdog failed.".into());
    }
    struct WdAttrGuard(*mut c_void);
    impl Drop for WdAttrGuard {
        fn drop(&mut self) {
            unsafe {
                DeleteProcThreadAttributeList(self.0);
            }
        }
    }
    let _attr_guard = WdAttrGuard(attr_ptr);

    let inherit_handles = [dup_job.0, dup_owner.0, in_read.0, out_write.0, err_write.0];
    if unsafe {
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
        return Err("UpdateProcThreadAttribute(HANDLE_LIST) for watchdog failed.".into());
    }

    let subject_args = match &config.subject {
        WatchdogSubject::Build { build_id, step } => {
            format!("--purpose build --build-id {build_id} --step {step}")
        }
        WatchdogSubject::Debug { session_id } => {
            format!("--purpose debug --session-id {session_id}")
        }
    };
    let cmdline = format!(
        "\"{}\" --job-handle {} --owner-handle {} --owner-pid {} --owner-creation-time {} {subject_args} --containment-id {} --db-path \"{}\"",
        config.executable.display(),
        dup_job.0 as usize,
        dup_owner.0 as usize,
        owner_pid,
        owner_creation_time_100ns,
        config.containment_instance_id,
        config.db_path.display()
    );
    let app_w = to_wide_null(&config.executable.to_string_lossy());
    let mut cmd_w = to_wide_null(&cmdline);
    let wd_dir = config.executable.parent().unwrap_or_else(|| Path::new("."));
    let dir_w = to_wide_null(&wd_dir.to_string_lossy());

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
            std_input: in_read.0,
            std_output: out_write.0,
            std_error: err_write.0,
        },
        attribute_list: attr_ptr,
    };

    let mut pi = ProcessInformation::default();
    let created = unsafe {
        CreateProcessW(
            app_w.as_ptr(),
            cmd_w.as_mut_ptr(),
            null(),
            null(),
            TRUE,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW,
            null(),
            dir_w.as_ptr(),
            &raw mut si,
            &raw mut pi,
        )
    };
    drop(_exe_lock);
    drop(dup_job);
    drop(dup_owner);
    drop(in_read);
    drop(out_write);
    drop(err_write);

    if created == FALSE {
        return Err(format!(
            "CreateProcessW failed for watchdog: {}",
            std::io::Error::last_os_error()
        ));
    }
    let proc_h = OwnedHandle(pi.process);
    let _thread_h = OwnedHandle(pi.thread);
    let _err_file = unsafe { File::from_raw_handle(err_read.0) };
    std::mem::forget(err_read);

    let out_file = unsafe { File::from_raw_handle(out_read.0) };
    std::mem::forget(out_read);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(out_file);
        let mut line = String::new();
        let res = reader.read_line(&mut line).map(|n| (n, line));
        let _ = tx.send(res);
    });

    let ack_line = match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok((n, line))) if n > 0 => line,
        Ok(Ok(_)) => {
            unsafe {
                TerminateProcess(proc_h.0, 1);
            }
            return Err("Watchdog closed stdout before acknowledging readiness.".into());
        }
        Ok(Err(e)) => {
            unsafe {
                TerminateProcess(proc_h.0, 1);
            }
            return Err(format!("Failed reading watchdog readiness: {e}"));
        }
        Err(_) => {
            unsafe {
                TerminateProcess(proc_h.0, 1);
            }
            return Err("Timed out waiting for watchdog readiness acknowledgement.".into());
        }
    };

    let ack: WatchdogReadyAck = serde_json::from_str(ack_line.trim()).map_err(|e| {
        unsafe {
            TerminateProcess(proc_h.0, 1);
        }
        format!("Malformed watchdog readiness ack: {e}")
    })?;
    if !ack.ready
        || ack.containment_instance_id != config.containment_instance_id
        || ack.watchdog_pid == 0
        || ack.watchdog_creation_time_100ns == 0
    {
        unsafe {
            TerminateProcess(proc_h.0, 1);
        }
        return Err("Watchdog readiness acknowledgement failed validation.".into());
    }

    let stdin_file = unsafe { File::from_raw_handle(in_write.0) };
    std::mem::forget(in_write);

    let child = WatchdogChild {
        process: proc_h,
        stdin_write: Some(stdin_file),
        binding: WatchdogBinding {
            containment_instance_id: ack.containment_instance_id,
            owner_pid,
            owner_creation_time_100ns,
            watchdog_pid: ack.watchdog_pid,
            watchdog_creation_time_100ns: ack.watchdog_creation_time_100ns,
        },
    };
    if !child.is_alive() {
        return Err("Watchdog exited immediately after readiness acknowledgement.".into());
    }
    Ok(child)
}

#[derive(Debug, Clone)]
pub struct WorkerTerminationWitness {
    pub root_pid: u32,
    pub creation_time_100ns: u64,
    pub exit_code: u32,
    pub total_processes_spawned: u32,
    pub remaining_active_processes: u32,
    pub quiescence_proven: bool,
    pub watchdog_binding: Option<WatchdogBinding>,
}

pub struct ContainedWorker {
    job: OwnedHandle,
    process: OwnedHandle,
    _thread: OwnedHandle,
    stdin_write: Option<File>,
    stdout_reader: Option<BufReader<File>>,
    stderr_read: Option<File>,
    watchdog: Option<WatchdogChild>,
    pub root_pid: u32,
    pub creation_time_100ns: u64,
}

impl ContainedWorker {
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_verified(
        executable: &Path,
        expected_exe_sha256: &str,
        worker_artifact: &Path,
        expected_artifact_sha256: Option<&str>,
        command_line: &str,
        working_dir: &Path,
        max_processes: u32,
        job_memory_bytes: usize,
    ) -> Result<Self, String> {
        Self::spawn_verified_with_extra_env(
            executable,
            expected_exe_sha256,
            worker_artifact,
            expected_artifact_sha256,
            command_line,
            working_dir,
            max_processes,
            job_memory_bytes,
            &[],
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_verified_with_extra_env(
        executable: &Path,
        expected_exe_sha256: &str,
        worker_artifact: &Path,
        expected_artifact_sha256: Option<&str>,
        command_line: &str,
        working_dir: &Path,
        max_processes: u32,
        job_memory_bytes: usize,
        extra_env: &[String],
    ) -> Result<Self, String> {
        Self::spawn_verified_with_witness_hook(
            executable,
            expected_exe_sha256,
            worker_artifact,
            expected_artifact_sha256,
            command_line,
            working_dir,
            max_processes,
            job_memory_bytes,
            extra_env,
            |_, _| Ok(()),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_verified_with_witness_hook<F>(
        executable: &Path,
        expected_exe_sha256: &str,
        worker_artifact: &Path,
        expected_artifact_sha256: Option<&str>,
        command_line: &str,
        working_dir: &Path,
        max_processes: u32,
        job_memory_bytes: usize,
        extra_env: &[String],
        before_resume: F,
    ) -> Result<Self, String>
    where
        F: FnOnce(u32, u64) -> Result<(), String>,
    {
        Self::spawn_verified_with_watchdog(
            executable,
            expected_exe_sha256,
            worker_artifact,
            expected_artifact_sha256,
            command_line,
            working_dir,
            max_processes,
            job_memory_bytes,
            extra_env,
            None,
            |pid, ctime, _| before_resume(pid, ctime),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_verified_with_watchdog<F>(
        executable: &Path,
        expected_exe_sha256: &str,
        worker_artifact: &Path,
        expected_artifact_sha256: Option<&str>,
        command_line: &str,
        working_dir: &Path,
        max_processes: u32,
        job_memory_bytes: usize,
        extra_env: &[String],
        watchdog_config: Option<&WatchdogConfig>,
        before_resume: F,
    ) -> Result<Self, String>
    where
        F: FnOnce(u32, u64, Option<&WatchdogBinding>) -> Result<(), String>,
    {
        let _exe_lock =
            verify_and_lock_exe_inner(executable, expected_exe_sha256, "Executable", false)?;
        let actual_art_hash = sha256_hex_file(worker_artifact)?;
        if let Some(expected_art) = expected_artifact_sha256
            && !actual_art_hash.eq_ignore_ascii_case(expected_art)
        {
            return Err(format!(
                "Worker artifact SHA-256 mismatch: expected {expected_art}, got {actual_art_hash}"
            ));
        }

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
        if unsafe {
            SetInformationJobObject(
                job.0,
                JOB_OBJECT_EXTENDED_LIMIT_CLASS,
                (&raw const ext_limits).cast(),
                size_of::<ExtendedLimitInformation>() as u32,
            )
        } == FALSE
        {
            return Err("SetInformationJobObject failed".into());
        }

        let watchdog = if let Some(cfg) = watchdog_config {
            Some(spawn_watchdog(job.0, cfg)?)
        } else {
            None
        };

        let sa_inherit = SecurityAttributes {
            length: size_of::<SecurityAttributes>() as u32,
            security_descriptor: null_mut(),
            inherit_handle: TRUE,
        };
        let (mut in_r, mut in_w) = (null_mut(), null_mut());
        let (mut out_r, mut out_w) = (null_mut(), null_mut());
        let (mut err_r, mut err_w) = (null_mut(), null_mut());
        if unsafe { CreatePipe(&raw mut in_r, &raw mut in_w, &raw const sa_inherit, 0) } == FALSE
            || unsafe { CreatePipe(&raw mut out_r, &raw mut out_w, &raw const sa_inherit, 0) }
                == FALSE
            || unsafe { CreatePipe(&raw mut err_r, &raw mut err_w, &raw const sa_inherit, 0) }
                == FALSE
        {
            return Err("CreatePipe failed".into());
        }
        let in_read = OwnedHandle(in_r);
        let in_write = OwnedHandle(in_w);
        let out_read = OwnedHandle(out_r);
        let out_write = OwnedHandle(out_w);
        let err_read = OwnedHandle(err_r);
        let err_write = OwnedHandle(err_w);
        unsafe {
            SetHandleInformation(in_write.0, HANDLE_FLAG_INHERIT, 0);
            SetHandleInformation(out_read.0, HANDLE_FLAG_INHERIT, 0);
            SetHandleInformation(err_read.0, HANDLE_FLAG_INHERIT, 0);
        }

        let mut attr_size: usize = 0;
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), 2, 0, &raw mut attr_size);
        }
        let mut attr_buf = vec![0u8; attr_size];
        let attr_ptr = attr_buf.as_mut_ptr().cast::<c_void>();
        if unsafe { InitializeProcThreadAttributeList(attr_ptr, 2, 0, &raw mut attr_size) } == FALSE
        {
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
        let inherit_handles = [in_read.0, out_write.0, err_write.0];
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
                std_input: in_read.0,
                std_output: out_write.0,
                std_error: err_write.0,
            },
            attribute_list: attr_ptr,
        };

        let app_w = to_wide_null(&executable.to_string_lossy());
        let mut cmd_w = to_wide_null(command_line);
        let dir_w = to_wide_null(&working_dir.to_string_lossy());
        let mut env_pairs: Vec<String> = [
            "SystemRoot=C:\\Windows",
            "DOTNET_CLI_TELEMETRY_OPTOUT=1",
            "DOTNET_MULTILEVEL_LOOKUP=0",
            "DOTNET_NOLOGO=1",
            "DOTNET_SKIP_FIRST_TIME_EXPERIENCE=1",
            "MACROVIX_WORKER_CONTAINED=1",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        // Propagate the parent's hardware architecture so worker-side
        // `platform.machine()`-style lookups do not depend on WMI latency:
        // CPython's `_wmi` client abandons cold connections before they
        // complete, and its fallback reads this variable.
        if let Ok(arch) = std::env::var("PROCESSOR_ARCHITECTURE") {
            let valid =
                !arch.is_empty() && arch.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if valid {
                env_pairs.push(format!("PROCESSOR_ARCHITECTURE={arch}"));
            }
        }
        let mut env_block = Vec::new();
        for pair in &env_pairs {
            env_block.extend_from_slice(&to_wide_null(pair));
        }
        for pair in extra_env {
            env_block.extend_from_slice(&to_wide_null(pair));
        }
        env_block.push(0);

        let mut pi = ProcessInformation::default();
        let created = unsafe {
            CreateProcessW(
                app_w.as_ptr(),
                cmd_w.as_mut_ptr(),
                null(),
                null(),
                TRUE,
                EXTENDED_STARTUPINFO_PRESENT
                    | CREATE_UNICODE_ENVIRONMENT
                    | CREATE_NO_WINDOW
                    | CREATE_SUSPENDED,
                env_block.as_ptr().cast(),
                dir_w.as_ptr(),
                &raw mut si,
                &raw mut pi,
            )
        };
        drop(_exe_lock);
        if created == FALSE {
            return Err("CreateProcessW failed".into());
        }

        let proc_h = OwnedHandle(pi.process);
        let thread_h = OwnedHandle(pi.thread);
        drop(in_read);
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

        let wd_binding_ref = watchdog.as_ref().map(|w| &w.binding);
        if let Err(err) = before_resume(pi.process_id, creation_time_100ns, wd_binding_ref) {
            unsafe {
                TerminateJobObject(job.0, 1);
            }
            return Err(err);
        }
        if let Some(wd) = watchdog.as_ref()
            && !wd.is_alive()
        {
            unsafe {
                TerminateJobObject(job.0, 1);
            }
            return Err("Job watchdog died before worker resume.".into());
        }
        if unsafe { ResumeThread(thread_h.0) } == u32::MAX {
            unsafe {
                TerminateJobObject(job.0, 1);
            }
            return Err("ResumeThread failed after witness capture.".into());
        }

        let stdin_file = unsafe { File::from_raw_handle(in_write.0) };
        let stdout_file = unsafe { File::from_raw_handle(out_read.0) };
        let stderr_file = unsafe { File::from_raw_handle(err_read.0) };
        std::mem::forget(in_write);
        std::mem::forget(out_read);
        std::mem::forget(err_read);

        Ok(Self {
            job,
            process: proc_h,
            _thread: thread_h,
            stdin_write: Some(stdin_file),
            stdout_reader: Some(BufReader::new(stdout_file)),
            stderr_read: Some(stderr_file),
            watchdog,
            root_pid: pi.process_id,
            creation_time_100ns,
        })
    }

    pub fn send_line(&mut self, json_line: &str) -> Result<(), String> {
        if json_line.len() > MAX_WORKER_FRAME_BYTES {
            return Err("Request exceeds MAX_WORKER_FRAME_BYTES (64 KiB).".into());
        }
        let stdin = self.stdin_write.as_mut().ok_or("stdin already closed")?;
        stdin
            .write_all(json_line.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .and_then(|()| stdin.flush())
            .map_err(|e| format!("write stdin: {e}"))
    }

    pub fn read_json_line(&mut self) -> Result<serde_json::Value, String> {
        let reader = self.stdout_reader.as_mut().ok_or("stdout already closed")?;
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("read stdout: {e}"))?;
        if n == 0 {
            return Err("Worker closed stdout unexpectedly (EOF).".into());
        }
        if line.len() > MAX_WORKER_FRAME_BYTES * 2 {
            return Err("Worker response exceeded bounded frame limit.".into());
        }
        serde_json::from_str(line.trim()).map_err(|e| format!("Malformed JSON from worker: {e}"))
    }

    pub fn termination_handle(&self) -> Result<JobTerminationHandle, String> {
        let current_proc = unsafe { GetCurrentProcess() };
        let mut dup_raw = null_mut();
        if unsafe {
            DuplicateHandle(
                current_proc,
                self.job.0,
                current_proc,
                &raw mut dup_raw,
                JOB_OBJECT_QUERY | JOB_OBJECT_TERMINATE,
                FALSE,
                0,
            )
        } == FALSE
        {
            return Err("DuplicateHandle(job) for termination handle failed.".into());
        }
        Ok(JobTerminationHandle {
            job: std::sync::Arc::new(OwnedHandle(dup_raw)),
        })
    }

    pub fn send_dap_request_raw(&mut self, json_payload: &str) -> Result<(), String> {
        crate::external_debugger::ExternalDebuggerService::validate_frame_size(json_payload.len())
            .map_err(|e| e.to_string())?;
        let frame = format!(
            "Content-Length: {}\r\n\r\n{}",
            json_payload.len(),
            json_payload
        );
        let stdin = self
            .stdin_write
            .as_mut()
            .ok_or("DAP stdin already closed")?;
        stdin
            .write_all(frame.as_bytes())
            .and_then(|()| stdin.flush())
            .map_err(|e| format!("Failed to write DAP request: {e}"))
    }

    pub fn read_dap_message(&mut self) -> Result<serde_json::Value, String> {
        let reader = self
            .stdout_reader
            .as_mut()
            .ok_or("DAP stdout already closed")?;
        let mut content_len: Option<usize> = None;
        let mut header_lines = 0usize;
        loop {
            header_lines += 1;
            if header_lines > 64 {
                return Err("Too many DAP header lines.".into());
            }
            let mut line = String::new();
            let n = reader
                .read_line(&mut line)
                .map_err(|e| format!("Failed to read DAP header: {e}"))?;
            if n == 0 {
                return Err("DAP adapter closed stdout unexpectedly (EOF).".into());
            }
            if line.len() > 8_192 {
                return Err("DAP header line exceeded limit.".into());
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                break;
            }
            if let Some((name, val)) = trimmed.split_once(':')
                && name.trim().eq_ignore_ascii_case("Content-Length")
            {
                content_len = Some(
                    val.trim()
                        .parse::<usize>()
                        .map_err(|_| "Invalid Content-Length header in DAP message.")?,
                );
            }
        }
        let len = content_len.ok_or("Missing Content-Length in DAP response.")?;
        crate::external_debugger::ExternalDebuggerService::validate_frame_size(len)
            .map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; len];
        reader
            .read_exact(&mut buf)
            .map_err(|e| format!("Failed to read DAP body: {e}"))?;
        serde_json::from_slice(&buf).map_err(|e| format!("Malformed JSON in DAP response: {e}"))
    }

    pub fn read_dap_response_for_seq(
        &mut self,
        seq: i64,
        max_messages: usize,
    ) -> Result<serde_json::Value, String> {
        for _ in 0..max_messages.max(1) {
            let msg = self.read_dap_message()?;
            if msg.get("type").and_then(|t| t.as_str()) == Some("response")
                && msg.get("request_seq").and_then(|r| r.as_i64()) == Some(seq)
            {
                return Ok(msg);
            }
        }
        Err("DAP adapter did not return matching response within bounded message limit.".into())
    }

    pub fn terminate_and_prove_quiescence(
        self,
        exit_code_for_kill: u32,
        wait_timeout: Duration,
    ) -> WorkerTerminationWitness {
        let (witness, watchdog) =
            self.terminate_and_prove_quiescence_with_watchdog(exit_code_for_kill, wait_timeout);
        if let Some(wd) = watchdog {
            wd.shutdown_gracefully();
        }
        witness
    }

    pub fn terminate_and_prove_quiescence_with_watchdog(
        mut self,
        exit_code_for_kill: u32,
        wait_timeout: Duration,
    ) -> (WorkerTerminationWitness, Option<WatchdogChild>) {
        self.stdin_write.take();
        let wait_ms = wait_timeout.as_millis().min(30_000) as u32;
        if unsafe { WaitForSingleObject(self.process.0, wait_ms) } != WAIT_OBJECT_0 {
            unsafe {
                TerminateJobObject(self.job.0, exit_code_for_kill);
            }
        }

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut acct = BasicAccountingInformation::default();
        while Instant::now() < deadline {
            let ok = unsafe {
                QueryInformationJobObject(
                    self.job.0,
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
        let mut exit_code = 0u32;
        unsafe {
            GetExitCodeProcess(self.process.0, &raw mut exit_code);
        }
        let watchdog = self.watchdog.take();
        let watchdog_binding = watchdog.as_ref().map(|w| w.binding.clone());
        let witness = WorkerTerminationWitness {
            root_pid: self.root_pid,
            creation_time_100ns: self.creation_time_100ns,
            exit_code,
            total_processes_spawned: acct.total_processes,
            remaining_active_processes: acct.active_processes,
            quiescence_proven: acct.active_processes == 0,
            watchdog_binding,
        };
        (witness, watchdog)
    }

    pub fn read_bounded_stderr(&mut self) -> String {
        let Some(mut err) = self.stderr_read.take() else {
            return String::new();
        };
        let mut buf = vec![0u8; MAX_STDIO_CAPTURE_BYTES];
        let n = err.read(&mut buf).unwrap_or(0);
        String::from_utf8_lossy(&buf[..n]).into_owned()
    }

    pub fn wait_and_collect_output(
        mut self,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> WorkspaceScriptOutcome {
        self.stdin_write.take();
        let stdout_reader = self.stdout_reader.take();
        let stderr_file = self.stderr_read.take();

        let stdout_handle = std::thread::spawn(move || {
            let mut lines = Vec::new();
            if let Some(reader) = stdout_reader {
                let mut total_bytes = 0usize;
                for line in reader.lines().map_while(Result::ok) {
                    if lines.len() >= 1000 || total_bytes >= 262_144 {
                        break;
                    }
                    total_bytes += line.len();
                    lines.push(line);
                }
            }
            lines
        });

        let stderr_handle = std::thread::spawn(move || {
            let mut lines = Vec::new();
            if let Some(file) = stderr_file {
                let reader = BufReader::new(file);
                let mut total_bytes = 0usize;
                for line in reader.lines().map_while(Result::ok) {
                    if lines.len() >= 1000 || total_bytes >= 262_144 {
                        break;
                    }
                    total_bytes += line.len();
                    lines.push(line);
                }
            }
            lines
        });

        let deadline = Instant::now() + timeout;
        let mut exited_cleanly = false;
        let mut timed_out = false;
        let mut cancelled = false;
        let mut watchdog_failed = false;
        loop {
            if cancel.load(Ordering::Acquire) {
                cancelled = true;
                break;
            }
            if let Some(wd) = self.watchdog.as_ref()
                && !wd.is_alive()
            {
                watchdog_failed = true;
                break;
            }
            let wait = unsafe { WaitForSingleObject(self.process.0, 25) };
            if wait == WAIT_OBJECT_0 {
                exited_cleanly = true;
                break;
            }
            if Instant::now() >= deadline {
                timed_out = true;
                break;
            }
        }

        let (witness, watchdog_shutdown) =
            self.terminate_and_prove_quiescence_with_watchdog(1, Duration::from_millis(250));
        let exit_code = if exited_cleanly {
            Some(witness.exit_code)
        } else {
            None
        };
        let stdout_lines = stdout_handle.join().unwrap_or_default();
        let stderr_lines = stderr_handle.join().unwrap_or_default();
        WorkspaceScriptOutcome {
            exit_code,
            timed_out,
            cancelled,
            watchdog_failed,
            stdout_lines,
            stderr_lines,
            witness,
            watchdog_shutdown,
        }
    }
}

#[derive(Debug)]
pub struct WorkspaceScriptOutcome {
    pub exit_code: Option<u32>,
    pub timed_out: bool,
    pub cancelled: bool,
    pub watchdog_failed: bool,
    pub stdout_lines: Vec<String>,
    pub stderr_lines: Vec<String>,
    pub witness: WorkerTerminationWitness,
    pub watchdog_shutdown: Option<WatchdogChild>,
}

/// Independent OS process liveness check (`OpenProcess` + `GetExitCodeProcess == STILL_ACTIVE`).
pub fn is_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid) };
    if handle.is_null() {
        return false;
    }
    let _guard = OwnedHandle(handle);
    let mut exit_code: u32 = 0;
    let ok = unsafe { GetExitCodeProcess(handle, &raw mut exit_code) };
    ok != FALSE && exit_code == STILL_ACTIVE
}

/// Retained kernel process handle (`SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION`)
/// opened before owner termination so quiescence is proven by waiting on the
/// signalled handle + creation-time identity, never by PID absence alone.
pub struct RetainedProcessHandle {
    handle: OwnedHandle,
    pub pid: u32,
    pub creation_time_100ns: u64,
}

impl RetainedProcessHandle {
    pub fn retain(pid: u32) -> Result<Self, String> {
        if pid == 0 {
            return Err("Invalid PID 0 cannot be retained.".into());
        }
        let raw =
            unsafe { OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid) };
        if raw.is_null() {
            let err = unsafe { GetLastError() };
            return if err == ERROR_ACCESS_DENIED {
                Err(format!(
                    "OpenProcess({pid}) failed with ERROR_ACCESS_DENIED (5); termination unverified."
                ))
            } else {
                Err(format!(
                    "OpenProcess({pid}) failed with Win32 error {err}; termination unverified."
                ))
            };
        }
        let handle = OwnedHandle(raw);
        let mut ft_create = FileTime::default();
        let mut ft_exit = FileTime::default();
        let mut ft_kernel = FileTime::default();
        let mut ft_user = FileTime::default();
        let got_times = unsafe {
            GetProcessTimes(
                handle.0,
                &raw mut ft_create,
                &raw mut ft_exit,
                &raw mut ft_kernel,
                &raw mut ft_user,
            )
        };
        if got_times == FALSE {
            return Err(format!("GetProcessTimes({pid}) failed."));
        }
        let creation_time_100ns = (u64::from(ft_create.high) << 32) | u64::from(ft_create.low);
        Ok(Self {
            handle,
            pid,
            creation_time_100ns,
        })
    }

    pub fn wait_signalled(self, timeout: Duration) -> Result<u32, String> {
        let wait_ms = timeout.as_millis().min(30_000) as u32;
        let wait_res = unsafe { WaitForSingleObject(self.handle.0, wait_ms) };
        if wait_res != WAIT_OBJECT_0 {
            return Err(format!(
                "Retained handle for PID {} not signalled (wait={wait_res}).",
                self.pid
            ));
        }
        let mut exit_code: u32 = 0;
        let ok = unsafe { GetExitCodeProcess(self.handle.0, &raw mut exit_code) };
        if ok == FALSE || exit_code == STILL_ACTIVE {
            return Err(format!(
                "PID {} still active or exit code unavailable after signal.",
                self.pid
            ));
        }
        Ok(exit_code)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessExitVerification {
    NotFound,
    PidReused { actual_creation_time_100ns: u64 },
    Exited { exit_code: u32 },
    StillActive,
}

/// Verify via OS kernel handles whether a previously dispatched `(pid, creation_time_100ns)`
/// has definitively exited, accounting for PID reuse and access-denied failures.
pub fn verify_process_identity_exited(
    pid: u32,
    expected_creation_time_100ns: u64,
) -> Result<ProcessExitVerification, String> {
    if pid == 0 || expected_creation_time_100ns == 0 {
        return Err("Invalid PID or creation time for process identity verification.".into());
    }
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid) };
    if raw.is_null() {
        let err = unsafe { GetLastError() };
        return match err {
            ERROR_INVALID_PARAMETER => Ok(ProcessExitVerification::NotFound),
            ERROR_ACCESS_DENIED => Err(format!(
                "OpenProcess({pid}) failed with ERROR_ACCESS_DENIED (5); quiescence unverified."
            )),
            _ => Err(format!(
                "OpenProcess({pid}) failed with Win32 error {err}; quiescence unverified."
            )),
        };
    }
    let handle = OwnedHandle(raw);
    let mut ft_create = FileTime::default();
    let mut ft_exit = FileTime::default();
    let mut ft_kernel = FileTime::default();
    let mut ft_user = FileTime::default();
    let got_times = unsafe {
        GetProcessTimes(
            handle.0,
            &raw mut ft_create,
            &raw mut ft_exit,
            &raw mut ft_kernel,
            &raw mut ft_user,
        )
    };
    if got_times == FALSE {
        return Err(format!(
            "GetProcessTimes({pid}) failed; process identity unverified."
        ));
    }
    let actual_creation_time_100ns = (u64::from(ft_create.high) << 32) | u64::from(ft_create.low);
    if actual_creation_time_100ns != expected_creation_time_100ns {
        return Ok(ProcessExitVerification::PidReused {
            actual_creation_time_100ns,
        });
    }
    let mut exit_code: u32 = 0;
    if unsafe { GetExitCodeProcess(handle.0, &raw mut exit_code) } == FALSE {
        return Err(format!("GetExitCodeProcess({pid}) failed."));
    }
    if exit_code == STILL_ACTIVE {
        Ok(ProcessExitVerification::StillActive)
    } else {
        Ok(ProcessExitVerification::Exited { exit_code })
    }
}
