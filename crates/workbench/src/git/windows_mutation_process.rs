//! Narrow, creation-time-contained process runner for mutation-capable Git
//! commands. Read-only Git inspection continues to use `std::process::Command`.
//!
//! Job-list membership is applied by CreateProcessW before the child can run.
//! The explicit handle list gives Git only NUL stdin and its two output pipes;
//! in particular, the non-inheritable Job Object handle is never inherited.

#![cfg(windows)]

use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString, c_void},
    io::{self, Read},
    os::windows::ffi::{OsStrExt, OsStringExt},
    os::windows::io::FromRawHandle,
    path::Path,
    process::ExitStatus,
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use super::{GitInspectionError, trusted_git_exec_path, trusted_git_path};

type Handle = *mut c_void;
type Bool = i32;

const FALSE: Bool = 0;
const TRUE: Bool = 1;
const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;
const JOB_OBJECT_BASIC_ACCOUNTING_INFORMATION_CLASS: i32 = 1;
const JOB_OBJECT_BASIC_PROCESS_ID_LIST_CLASS: i32 = 3;
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
const PROC_THREAD_ATTRIBUTE_HANDLE_LIST: usize = 0x0002_0002;
const PROC_THREAD_ATTRIBUTE_JOB_LIST: usize = 0x0002_000d;
const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
const STARTF_USESTDHANDLES: u32 = 0x0000_0100;
const HANDLE_FLAG_INHERIT: u32 = 0x0000_0001;
const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 258;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const MAX_CLEANUP_WAIT: Duration = Duration::from_secs(5);

#[repr(C)]
struct SecurityAttributes {
    length: u32,
    security_descriptor: *mut c_void,
    inherit_handle: Bool,
}

#[repr(C)]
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
struct IoCounters {
    read_operation_count: u64,
    write_operation_count: u64,
    other_operation_count: u64,
    read_transfer_count: u64,
    write_transfer_count: u64,
    other_transfer_count: u64,
}

#[repr(C)]
struct BasicAccountingInformation {
    total_user_time: i64,
    total_kernel_time: i64,
    period_user_time: i64,
    period_kernel_time: i64,
    total_page_faults: u32,
    total_processes: u32,
    active_processes: u32,
    terminated_processes: u32,
}

#[repr(C)]
struct ExtendedLimitInformation {
    basic_limit_information: BasicLimitInformation,
    io_info: IoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

const _: [(); 64] = [(); std::mem::size_of::<BasicLimitInformation>()];
const _: [(); 144] = [(); std::mem::size_of::<ExtendedLimitInformation>()];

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
    reserved2_size: u16,
    reserved2: *mut u8,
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
struct ProcessInformation {
    process: Handle,
    thread: Handle,
    process_id: u32,
    thread_id: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(attributes: *const SecurityAttributes, name: *const u16) -> Handle;
    fn SetInformationJobObject(
        job: Handle,
        information_class: i32,
        information: *const c_void,
        information_length: u32,
    ) -> Bool;
    fn TerminateJobObject(job: Handle, exit_code: u32) -> Bool;
    fn QueryInformationJobObject(
        job: Handle,
        information_class: i32,
        information: *mut c_void,
        information_length: u32,
        return_length: *mut u32,
    ) -> Bool;
    fn CreatePipe(
        read_pipe: *mut Handle,
        write_pipe: *mut Handle,
        attributes: *const SecurityAttributes,
        size: u32,
    ) -> Bool;
    fn SetHandleInformation(handle: Handle, mask: u32, flags: u32) -> Bool;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share_mode: u32,
        attributes: *const c_void,
        creation: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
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
        previous: *mut c_void,
        return_size: *mut usize,
    ) -> Bool;
    fn DeleteProcThreadAttributeList(list: *mut c_void);
    fn CreateProcessW(
        application: *const u16,
        command_line: *mut u16,
        process_attributes: *const SecurityAttributes,
        thread_attributes: *const SecurityAttributes,
        inherit_handles: Bool,
        creation_flags: u32,
        environment: *const c_void,
        current_directory: *const u16,
        startup: *const StartupInfoW,
        process_information: *mut ProcessInformation,
    ) -> Bool;
    fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
    fn GetExitCodeProcess(process: Handle, exit_code: *mut u32) -> Bool;
    fn CloseHandle(handle: Handle) -> Bool;
    fn GetHandleInformation(handle: Handle, flags: *mut u32) -> Bool;
    fn GetLastError() -> u32;
    fn SetLastError(error: u32);
    fn HeapAlloc(heap: Handle, flags: u32, bytes: usize) -> *mut c_void;
    fn HeapFree(heap: Handle, flags: u32, memory: *mut c_void) -> Bool;
    fn GetProcessHeap() -> Handle;
}

struct OwnedHandle(Handle);

impl OwnedHandle {
    fn new(handle: Handle) -> Result<Self, GitInspectionError> {
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            Err(GitInspectionError::Failed)
        } else {
            Ok(Self(handle))
        }
    }

    fn raw(&self) -> Handle {
        self.0
    }

    fn into_raw(mut self) -> Handle {
        let raw = self.0;
        self.0 = null_mut();
        raw
    }

    fn close(mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
            self.0 = null_mut();
        }
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
            self.0 = null_mut();
        }
    }
}

struct AttributeList {
    memory: *mut c_void,
    initialized: bool,
    // UpdateProcThreadAttribute retains this input pointer until the list is
    // destroyed. Keep it in the owner rather than a helper's stack frame.
    job_values: Box<[Handle; 1]>,
}

impl AttributeList {
    fn new(job: Handle, handles: &[Handle]) -> Result<Self, GitInspectionError> {
        let mut bytes = 0usize;
        unsafe {
            SetLastError(0);
            InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut bytes);
            if GetLastError() != ERROR_INSUFFICIENT_BUFFER || bytes == 0 {
                return Err(GitInspectionError::Failed);
            }
        }
        let memory = unsafe { HeapAlloc(GetProcessHeap(), 0, bytes) };
        if memory.is_null() {
            return Err(GitInspectionError::Failed);
        }
        let mut list = Self {
            memory,
            initialized: false,
            job_values: Box::new([job]),
        };
        if unsafe { InitializeProcThreadAttributeList(memory, 2, 0, &mut bytes) } == FALSE {
            return Err(GitInspectionError::Failed);
        }
        list.initialized = true;
        if unsafe {
            UpdateProcThreadAttribute(
                memory,
                0,
                PROC_THREAD_ATTRIBUTE_JOB_LIST,
                list.job_values.as_ptr().cast(),
                std::mem::size_of_val(&list.job_values),
                null_mut(),
                null_mut(),
            )
        } == FALSE
        {
            return Err(GitInspectionError::Failed);
        }
        if unsafe {
            UpdateProcThreadAttribute(
                memory,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                handles.as_ptr().cast(),
                std::mem::size_of_val(handles),
                null_mut(),
                null_mut(),
            )
        } == FALSE
        {
            return Err(GitInspectionError::Failed);
        }
        Ok(list)
    }
}

impl Drop for AttributeList {
    fn drop(&mut self) {
        unsafe {
            if self.initialized {
                DeleteProcThreadAttributeList(self.memory);
            }
            if !self.memory.is_null() {
                HeapFree(GetProcessHeap(), 0, self.memory);
                self.memory = null_mut();
            }
        }
    }
}

struct Job(OwnedHandle);

impl Job {
    fn create() -> Result<Self, GitInspectionError> {
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        let handle = OwnedHandle::new(raw)?;
        let mut handle_flags = 0u32;
        if unsafe { GetHandleInformation(handle.raw(), &mut handle_flags) } == FALSE
            || handle_flags & HANDLE_FLAG_INHERIT != 0
        {
            return Err(GitInspectionError::Failed);
        }
        let limits = zeroed_extended_limits();
        if unsafe {
            SetInformationJobObject(
                handle.raw(),
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                (&limits as *const ExtendedLimitInformation).cast(),
                std::mem::size_of::<ExtendedLimitInformation>() as u32,
            )
        } == FALSE
        {
            return Err(GitInspectionError::Failed);
        }
        let mut actual = zeroed_extended_limits();
        if unsafe {
            QueryInformationJobObject(
                handle.raw(),
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                (&mut actual as *mut ExtendedLimitInformation).cast(),
                std::mem::size_of::<ExtendedLimitInformation>() as u32,
                null_mut(),
            )
        } == FALSE
            || actual.basic_limit_information.limit_flags & JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE == 0
        {
            return Err(GitInspectionError::Failed);
        }
        Ok(Self(handle))
    }

    fn terminate(&self) {
        unsafe {
            TerminateJobObject(self.0.raw(), 1);
        }
    }

    fn wait_empty(&self, process: Handle, timeout: Duration) -> bool {
        let started = Instant::now();
        loop {
            let process_exited = unsafe { WaitForSingleObject(process, 0) == WAIT_OBJECT_0 };
            match self.quiescence_snapshot() {
                Ok((active, assigned, count, pids))
                    if process_exited
                        && active == 0
                        && assigned == 0
                        && count == 0
                        && pids.is_empty() =>
                {
                    return true;
                }
                _ if started.elapsed() >= timeout => return false,
                _ => thread::sleep(Duration::from_millis(10)),
            }
        }
    }

    fn quiescence_snapshot(&self) -> Result<(u32, usize, usize, Vec<u32>), GitInspectionError> {
        let mut accounting: BasicAccountingInformation = unsafe { std::mem::zeroed() };
        if unsafe {
            QueryInformationJobObject(
                self.0.raw(),
                JOB_OBJECT_BASIC_ACCOUNTING_INFORMATION_CLASS,
                (&mut accounting as *mut BasicAccountingInformation).cast(),
                std::mem::size_of::<BasicAccountingInformation>() as u32,
                null_mut(),
            )
        } == FALSE
        {
            return Err(GitInspectionError::RecoveryRequired);
        }
        const PID_CAPACITY: usize = 4096;
        let mut words = vec![0usize; PID_CAPACITY + 2];
        if unsafe {
            QueryInformationJobObject(
                self.0.raw(),
                JOB_OBJECT_BASIC_PROCESS_ID_LIST_CLASS,
                words.as_mut_ptr().cast(),
                std::mem::size_of_val(words.as_slice()) as u32,
                null_mut(),
            )
        } == FALSE
        {
            return Err(GitInspectionError::RecoveryRequired);
        }
        let assigned = words[0] as usize;
        let count = words[1] as usize;
        if count > PID_CAPACITY {
            return Err(GitInspectionError::RecoveryRequired);
        }
        let pids = words[2..2 + count].iter().map(|pid| *pid as u32).collect();
        Ok((accounting.active_processes, assigned, count, pids))
    }
}

fn zeroed_extended_limits() -> ExtendedLimitInformation {
    // All reserved and unused fields must be zero; only the approved close
    // behavior is configured.
    let mut limits: ExtendedLimitInformation = unsafe { std::mem::zeroed() };
    limits.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    limits
}

pub(super) fn run(
    executable: &Path,
    root: &Path,
    args: &[&str],
    max_output: usize,
    extra_env: &[(&OsStr, &OsStr)],
    timeout: Duration,
) -> Result<(Vec<u8>, ExitStatus), GitInspectionError> {
    let job = Job::create()?;
    let pipe_security = SecurityAttributes {
        length: std::mem::size_of::<SecurityAttributes>() as u32,
        security_descriptor: null_mut(),
        inherit_handle: TRUE,
    };
    let mut stdout_read = null_mut();
    let mut stdout_write = null_mut();
    let mut stderr_read = null_mut();
    let mut stderr_write = null_mut();
    if unsafe { CreatePipe(&mut stdout_read, &mut stdout_write, &pipe_security, 0) } == FALSE {
        return Err(GitInspectionError::Failed);
    }
    let stdout_read = OwnedHandle::new(stdout_read)?;
    let stdout_write = OwnedHandle::new(stdout_write)?;
    if unsafe { SetHandleInformation(stdout_read.raw(), HANDLE_FLAG_INHERIT, 0) } == FALSE {
        return Err(GitInspectionError::Failed);
    }
    if unsafe { CreatePipe(&mut stderr_read, &mut stderr_write, &pipe_security, 0) } == FALSE {
        return Err(GitInspectionError::Failed);
    }
    let stderr_read = OwnedHandle::new(stderr_read)?;
    let stderr_write = OwnedHandle::new(stderr_write)?;
    if unsafe { SetHandleInformation(stderr_read.raw(), HANDLE_FLAG_INHERIT, 0) } == FALSE {
        return Err(GitInspectionError::Failed);
    }
    let mut nul_name: Vec<u16> = OsStr::new("NUL").encode_wide().chain(Some(0)).collect();
    let stdin = OwnedHandle::new(unsafe {
        CreateFileW(
            nul_name.as_mut_ptr(),
            0x8000_0000,
            0x0000_0001 | 0x0000_0002,
            (&pipe_security as *const SecurityAttributes).cast(),
            3,
            0x0000_0080,
            null_mut(),
        )
    })?;

    let inherited = [stdin.raw(), stdout_write.raw(), stderr_write.raw()];
    for handle in inherited {
        let mut flags = 0u32;
        if unsafe { GetHandleInformation(handle, &mut flags) } == FALSE
            || flags & HANDLE_FLAG_INHERIT == 0
        {
            return Err(GitInspectionError::Failed);
        }
    }
    let attributes = AttributeList::new(job.0.raw(), &inherited)?;
    let mut startup = StartupInfoExW {
        startup_info: StartupInfoW {
            cb: std::mem::size_of::<StartupInfoExW>() as u32,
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
            reserved2_size: 0,
            reserved2: null_mut(),
            std_input: stdin.raw(),
            std_output: stdout_write.raw(),
            std_error: stderr_write.raw(),
        },
        attribute_list: attributes.memory,
    };

    let executable_wide = create_process_path(executable)?;
    let executable_argument = OsString::from_wide(&executable_wide[..executable_wide.len() - 1]);
    let mut command_line = build_command_line(&executable_argument, args)?;
    let mut current_directory = create_process_path(root)?;
    let environment = build_environment(extra_env)?;
    let mut process_info: ProcessInformation = unsafe { std::mem::zeroed() };
    let created = unsafe {
        CreateProcessW(
            executable_wide.as_ptr(),
            command_line.as_mut_ptr(),
            null(),
            null(),
            TRUE,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            environment.as_ptr().cast(),
            current_directory.as_mut_ptr(),
            (&mut startup as *mut StartupInfoExW).cast(),
            &mut process_info,
        )
    };
    if created == FALSE {
        return Err(GitInspectionError::Failed);
    }
    let process = OwnedHandle::new(process_info.process)?;
    let thread_handle = OwnedHandle::new(process_info.thread)?;
    drop(attributes);
    drop(stdin);
    drop(stdout_write);
    drop(stderr_write);
    thread_handle.close();

    #[cfg(test)]
    active_git_test_barrier(process_info.process_id, executable, args, extra_env);

    let stdout_file = unsafe { std::fs::File::from_raw_handle(stdout_read.into_raw()) };
    let stderr_file = unsafe { std::fs::File::from_raw_handle(stderr_read.into_raw()) };
    let exceeded = Arc::new(AtomicBool::new(false));
    let stdout_exceeded = Arc::clone(&exceeded);
    let stderr_exceeded = Arc::clone(&exceeded);
    let stdout_thread = match thread::Builder::new()
        .spawn(move || read_limited(stdout_file, max_output, stdout_exceeded))
    {
        Ok(thread) => thread,
        Err(_) => {
            job.terminate();
            if !job.wait_empty(process.raw(), MAX_CLEANUP_WAIT) {
                return Err(GitInspectionError::RecoveryRequired);
            }
            return Err(GitInspectionError::Failed);
        }
    };
    let stderr_thread = match thread::Builder::new()
        .spawn(move || read_limited(stderr_file, max_output, stderr_exceeded))
    {
        Ok(thread) => thread,
        Err(_) => {
            job.terminate();
            let quiescent = job.wait_empty(process.raw(), MAX_CLEANUP_WAIT);
            let _ = stdout_thread.join();
            return Err(if quiescent {
                GitInspectionError::Failed
            } else {
                GitInspectionError::RecoveryRequired
            });
        }
    };
    let started = Instant::now();
    let mut timed_out = false;
    let mut forced_descendant_cleanup = false;
    let mut process_exited = false;
    let process_status = loop {
        if exceeded.load(Ordering::Acquire) {
            job.terminate();
            break None;
        }
        if started.elapsed() >= timeout {
            timed_out = true;
            job.terminate();
            break None;
        }
        match unsafe { WaitForSingleObject(process.raw(), 10) } {
            WAIT_OBJECT_0 => {
                process_exited = true;
                let mut exit_code = 0;
                if unsafe { GetExitCodeProcess(process.raw(), &mut exit_code) } == FALSE {
                    job.terminate();
                    break None;
                }
                break Some(exit_code);
            }
            WAIT_TIMEOUT => {}
            _ => {
                job.terminate();
                break None;
            }
        }
    };

    let mut quiescent = process_exited && job.wait_empty(process.raw(), MAX_CLEANUP_WAIT);
    if !quiescent {
        job.terminate();
        if !job.wait_empty(process.raw(), MAX_CLEANUP_WAIT) {
            return Err(GitInspectionError::RecoveryRequired);
        }
        quiescent = true;
        forced_descendant_cleanup = process_exited;
    }
    if !quiescent {
        return Err(GitInspectionError::RecoveryRequired);
    }
    process.close();
    let stdout = stdout_thread
        .join()
        .map_err(|_| GitInspectionError::RecoveryRequired)?
        .map_err(|_| GitInspectionError::Failed)?;
    let _stderr = stderr_thread
        .join()
        .map_err(|_| GitInspectionError::RecoveryRequired)?
        .map_err(|_| GitInspectionError::Failed)?;
    if timed_out {
        return Err(GitInspectionError::TimedOut);
    }
    if exceeded.load(Ordering::Acquire) || stdout.len() > max_output {
        return Err(GitInspectionError::OutputLimit);
    }
    if forced_descendant_cleanup {
        return Err(GitInspectionError::RecoveryRequired);
    }
    let exit_code = process_status.ok_or(GitInspectionError::RecoveryRequired)?;
    use std::os::windows::process::ExitStatusExt;
    let status = ExitStatus::from_raw(exit_code);
    Ok((stdout, status))
}

#[cfg(test)]
fn active_git_test_barrier(
    process_id: u32,
    executable: &Path,
    args: &[&str],
    extra_env: &[(&OsStr, &OsStr)],
) {
    use std::io::Write;

    // This barrier is available only to the test binary and only when a
    // disposable-repository test explicitly provides a fresh ready-file path.
    // The actual Git child is already created in its containment Job Object.
    let Some(path) = std::env::var_os("MACROVIX_GIT_ACTIVE_TEST_READY") else {
        return;
    };
    let Some(expected_subcommand) = std::env::var_os("MACROVIX_GIT_ACTIVE_TEST_SUBCOMMAND") else {
        return;
    };
    if !args
        .iter()
        .any(|arg| OsStr::new(arg) == expected_subcommand)
    {
        return;
    }
    let path = Path::new(&path);
    let mut record = format!(
        "pid={process_id}\nexe={}\nargs={args:?}\n",
        executable.display()
    );
    for (key, value) in extra_env {
        record.push_str(&format!(
            "env:{}={}\n",
            key.to_string_lossy(),
            value.to_string_lossy()
        ));
    }
    let Ok(mut file) = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    else {
        return;
    };
    if file.write_all(record.as_bytes()).is_err() || file.sync_all().is_err() {
        return;
    }
    if std::env::var("MACROVIX_GIT_ACTIVE_TEST_HOLD").as_deref() == Ok("1") {
        // The controller independently opens and observes this exact Git
        // process, then terminates the owner. Do not resume the mutation.
        let mut byte = [0u8; 1];
        let _ = std::io::stdin().lock().read(&mut byte);
    }
}

fn read_limited<R: Read>(
    mut reader: R,
    limit: usize,
    exceeded: Arc<AtomicBool>,
) -> io::Result<Vec<u8>> {
    let mut output = Vec::with_capacity(limit.min(64 * 1024));
    let mut buffer = [0u8; 8192];
    loop {
        let remaining = limit.saturating_add(1).saturating_sub(output.len());
        if remaining == 0 {
            exceeded.store(true, Ordering::Release);
            break;
        }
        let read_length = remaining.min(buffer.len());
        let count = reader.read(&mut buffer[..read_length])?;
        if count == 0 {
            break;
        }
        output.extend_from_slice(&buffer[..count]);
        if output.len() > limit {
            exceeded.store(true, Ordering::Release);
            break;
        }
    }
    Ok(output)
}

fn create_process_path(path: &Path) -> Result<Vec<u16>, GitInspectionError> {
    let mut wide = path.as_os_str().encode_wide().collect::<Vec<_>>();
    let verbatim_prefix = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
    let unc_verbatim_prefix = [
        b'\\' as u16,
        b'\\' as u16,
        b'?' as u16,
        b'\\' as u16,
        b'U' as u16,
        b'N' as u16,
        b'C' as u16,
        b'\\' as u16,
    ];
    if wide.starts_with(&unc_verbatim_prefix) {
        wide.drain(..8);
        wide.splice(..0, [b'\\' as u16, b'\\' as u16]);
    } else if wide.starts_with(&verbatim_prefix) {
        wide.drain(..4);
    }
    // Keep CreateProcessW's directory in conventional MAX_PATH form;
    // unsupported long/verbatim roots fail closed instead of being truncated.
    if wide.len() >= 260 || wide.contains(&0) {
        return Err(GitInspectionError::UnsupportedConfiguration);
    }
    wide.push(0);
    Ok(wide)
}

fn build_command_line(executable: &OsStr, args: &[&str]) -> Result<Vec<u16>, GitInspectionError> {
    if executable.encode_wide().any(|unit| unit == 0)
        || args.iter().any(|argument| argument.contains('\0'))
    {
        return Err(GitInspectionError::Failed);
    }
    let mut output = Vec::new();
    for (index, argument) in std::iter::once(executable)
        .chain(args.iter().map(OsStr::new))
        .enumerate()
    {
        if index > 0 {
            output.push(' ' as u16);
        }
        output.extend(quote_windows_arg(argument));
    }
    output.push(0);
    Ok(output)
}

fn quote_windows_arg(argument: &OsStr) -> Vec<u16> {
    let value = argument.encode_wide().collect::<Vec<_>>();
    let mut result = Vec::with_capacity(value.len() + 2);
    result.push('"' as u16);
    let mut backslashes = 0usize;
    for unit in value {
        match unit {
            unit if unit == '\\' as u16 => backslashes += 1,
            unit if unit == '"' as u16 => {
                result.extend(std::iter::repeat_n('\\' as u16, backslashes * 2 + 1));
                result.push('"' as u16);
                backslashes = 0;
            }
            unit => {
                result.extend(std::iter::repeat_n('\\' as u16, backslashes));
                result.push(unit);
                backslashes = 0;
            }
        }
    }
    result.extend(std::iter::repeat_n('\\' as u16, backslashes * 2));
    result.push('"' as u16);
    result
}

fn build_environment(extra: &[(&OsStr, &OsStr)]) -> Result<Vec<u16>, GitInspectionError> {
    let mut values: BTreeMap<String, (OsString, OsString)> = BTreeMap::new();
    let defaults = [
        (OsString::from("PATH"), OsString::from(trusted_git_path())),
        (
            OsString::from("GIT_EXEC_PATH"),
            OsString::from(trusted_git_exec_path()),
        ),
        (OsString::from("SYSTEMROOT"), OsString::from(r"C:\Windows")),
        (OsString::from("WINDIR"), OsString::from(r"C:\Windows")),
        (OsString::from("GIT_OPTIONAL_LOCKS"), OsString::from("0")),
        (OsString::from("GIT_CONFIG_NOSYSTEM"), OsString::from("1")),
        (OsString::from("GIT_CONFIG_SYSTEM"), OsString::from("NUL")),
        (OsString::from("GIT_CONFIG_GLOBAL"), OsString::from("NUL")),
        (OsString::from("GIT_ATTR_NOSYSTEM"), OsString::from("1")),
        (OsString::from("GIT_TERMINAL_PROMPT"), OsString::from("0")),
        (OsString::from("GCM_INTERACTIVE"), OsString::from("Never")),
    ];
    for (key, value) in defaults {
        values.insert(key.to_string_lossy().to_ascii_lowercase(), (key, value));
    }
    for (key, value) in extra {
        if key.is_empty()
            || key.to_string_lossy().contains('=')
            || key.encode_wide().any(|unit| unit == 0)
            || value.encode_wide().any(|unit| unit == 0)
        {
            return Err(GitInspectionError::Failed);
        }
        let key = key.to_os_string();
        values.insert(
            key.to_string_lossy().to_ascii_lowercase(),
            (key, value.to_os_string()),
        );
    }
    let mut block = Vec::new();
    for (_, (key, value)) in values {
        block.extend(key.encode_wide());
        block.push('=' as u16);
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    Ok(block)
}
