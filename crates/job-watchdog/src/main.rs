//! Dedicated minimal F1-R5 Windows Job Object watchdog companion binary.
//!
//! Security boundaries:
//! - Accepts only a narrowly scoped Job Object handle (`JOB_OBJECT_QUERY | JOB_OBJECT_TERMINATE`)
//!   and Studio owner process handle (`SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION`) transferred
//!   via `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`.
//! - Never launches processes, shells, compiled assemblies, CorelDRAW, COM, VBA, or GMS.
//! - Verifies owner creation time via `GetProcessTimes` before acknowledging readiness.
//! - On owner termination without graceful shutdown, calls `TerminateJobObject`, polls
//!   `QueryInformationJobObject(JobObjectBasicAccountingInformation)` until `active_processes == 0`,
//!   closes its Job Object handle, and writes an append-only quiescence record for its
//!   `--purpose` subject: `build_watchdog_quiescence` (F1 builds) or
//!   `debug_watchdog_quiescence` (F2 external debug sessions).

#![forbid(unsafe_op_in_unsafe_fn)]

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
enum WatchdogSubject {
    Build { build_id: String, step: String },
    Debug { session_id: String },
}

#[derive(Debug, Clone)]
struct WatchdogArgs {
    job_handle: usize,
    owner_handle: usize,
    owner_pid: u32,
    owner_creation_time_100ns: u64,
    subject: WatchdogSubject,
    containment_instance_id: String,
    db_path: PathBuf,
}

#[derive(Debug, Serialize, Deserialize)]
struct ReadinessAck {
    ready: bool,
    watchdog_pid: u32,
    watchdog_creation_time_100ns: u64,
    containment_instance_id: String,
}

#[derive(Debug, Deserialize)]
struct ShutdownSignal {
    shutdown: bool,
}

fn is_valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_valid_step(step: &str) -> bool {
    matches!(step, "restore" | "compile")
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn sha256_hex(input: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let mut padded = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in w.iter_mut().take(16).enumerate() {
            let j = i * 4;
            *word = u32::from_be_bytes([chunk[j], chunk[j + 1], chunk[j + 2], chunk[j + 3]]);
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
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(out, "{word:08x}");
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn compute_quiescence_digest(
    subject_id: &str,
    subject_kind: &str,
    containment_instance_id: &str,
    owner_pid: u32,
    owner_creation_time_100ns: u64,
    watchdog_pid: u32,
    watchdog_creation_time_100ns: u64,
    worker_pid: u32,
    worker_creation_time_100ns: u64,
    evidence_source: &str,
    observed_at: i64,
) -> String {
    let canonical = format!(
        "v1|{subject_id}|{subject_kind}|{containment_instance_id}|{owner_pid}|{owner_creation_time_100ns}|{watchdog_pid}|{watchdog_creation_time_100ns}|{worker_pid}|{worker_creation_time_100ns}|0|1|{evidence_source}|{observed_at}"
    );
    sha256_hex(canonical.as_bytes())
}

fn parse_args<I>(args: I) -> Result<WatchdogArgs, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter();
    let _exe = iter.next();

    let mut job_handle: Option<usize> = None;
    let mut owner_handle: Option<usize> = None;
    let mut owner_pid: Option<u32> = None;
    let mut owner_creation_time_100ns: Option<u64> = None;
    let mut build_id: Option<String> = None;
    let mut step: Option<String> = None;
    let mut session_id: Option<String> = None;
    let mut purpose: Option<String> = None;
    let mut containment_instance_id: Option<String> = None;
    let mut db_path: Option<PathBuf> = None;

    while let Some(flag) = iter.next() {
        let value = iter
            .next()
            .ok_or_else(|| format!("missing value for argument {flag}"))?;
        match flag.as_str() {
            "--job-handle" => {
                job_handle = Some(
                    value
                        .parse::<usize>()
                        .map_err(|e| format!("invalid --job-handle: {e}"))?,
                );
            }
            "--owner-handle" => {
                owner_handle = Some(
                    value
                        .parse::<usize>()
                        .map_err(|e| format!("invalid --owner-handle: {e}"))?,
                );
            }
            "--owner-pid" => {
                owner_pid = Some(
                    value
                        .parse::<u32>()
                        .map_err(|e| format!("invalid --owner-pid: {e}"))?,
                );
            }
            "--owner-creation-time" => {
                owner_creation_time_100ns = Some(
                    value
                        .parse::<u64>()
                        .map_err(|e| format!("invalid --owner-creation-time: {e}"))?,
                );
            }
            "--purpose" => purpose = Some(value),
            "--build-id" => build_id = Some(value),
            "--step" => step = Some(value),
            "--session-id" => session_id = Some(value),
            "--containment-id" => containment_instance_id = Some(value),
            "--db-path" => db_path = Some(PathBuf::from(value)),
            other => return Err(format!("unknown argument {other}")),
        }
    }

    let job_handle = job_handle.ok_or("missing --job-handle")?;
    let owner_handle = owner_handle.ok_or("missing --owner-handle")?;
    let owner_pid = owner_pid.ok_or("missing --owner-pid")?;
    let owner_creation_time_100ns =
        owner_creation_time_100ns.ok_or("missing --owner-creation-time")?;
    let containment_instance_id = containment_instance_id.ok_or("missing --containment-id")?;
    let db_path = db_path.ok_or("missing --db-path")?;

    let subject = match purpose.as_deref() {
        Some("build") => {
            if session_id.is_some() {
                return Err("--session-id is not valid with --purpose build".to_string());
            }
            WatchdogSubject::Build {
                build_id: build_id.ok_or("missing --build-id")?,
                step: step.ok_or("missing --step")?,
            }
        }
        Some("debug") => {
            if build_id.is_some() || step.is_some() {
                return Err("--build-id and --step are not valid with --purpose debug".to_string());
            }
            WatchdogSubject::Debug {
                session_id: session_id.ok_or("missing --session-id")?,
            }
        }
        Some(other) => return Err(format!("unsupported --purpose {other}")),
        None => return Err("missing --purpose".to_string()),
    };

    if job_handle == 0 || owner_handle == 0 || owner_pid == 0 || owner_creation_time_100ns == 0 {
        return Err("handle, owner_pid, and owner_creation_time must be non-zero".to_string());
    }
    if !is_valid_identifier(&containment_instance_id) {
        return Err("invalid --containment-id".to_string());
    }
    match &subject {
        WatchdogSubject::Build { build_id, step } => {
            if !is_valid_identifier(build_id) {
                return Err("invalid --build-id".to_string());
            }
            if !is_valid_step(step) {
                return Err("invalid --step".to_string());
            }
        }
        WatchdogSubject::Debug { session_id } => {
            if !is_valid_identifier(session_id) {
                return Err("invalid --session-id".to_string());
            }
        }
    }
    validate_db_path(&db_path)?;

    Ok(WatchdogArgs {
        job_handle,
        owner_handle,
        owner_pid,
        owner_creation_time_100ns,
        subject,
        containment_instance_id,
        db_path,
    })
}

fn validate_db_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("db-path must be absolute".to_string());
    }
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("failed to inspect db-path {}: {e}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("db-path must be an existing regular file".to_string());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return Err("db-path must not be a reparse point".to_string());
        }
    }
    Ok(())
}

async fn persist_watchdog_quiescence(
    args: &WatchdogArgs,
    watchdog_pid: u32,
    watchdog_creation_time_100ns: u64,
) -> Result<(), String> {
    use sqlx::Row;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

    let options = SqliteConnectOptions::new()
        .filename(&args.db_path)
        .create_if_missing(false)
        .busy_timeout(Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .map_err(|e| format!("failed to open sqlite db: {e}"))?;

    let (subject_id, subject_kind): (String, String) = match &args.subject {
        WatchdogSubject::Build { build_id, step } => (build_id.clone(), step.clone()),
        WatchdogSubject::Debug { session_id } => (session_id.clone(), "debug".to_string()),
    };

    let witness_row = match &args.subject {
        WatchdogSubject::Build { .. } => {
            let build_id = subject_id.clone();
            let step = subject_kind.clone();
            sqlx::query(
                r#"
                SELECT root_pid, creation_time_100ns
                FROM build_process_witnesses
                WHERE build_id = ?1 AND step = ?2 AND containment_instance_id = ?3
                ORDER BY witness_id DESC
                LIMIT 1
                "#,
            )
            .bind(build_id)
            .bind(step)
            .bind(&args.containment_instance_id)
            .fetch_optional(&pool)
            .await
            .map_err(|e| format!("failed to query build_process_witnesses: {e}"))?
        }
        WatchdogSubject::Debug { .. } => sqlx::query(
            r#"
                SELECT root_pid, creation_time_100ns
                FROM debug_process_witnesses
                WHERE session_id = ?1 AND containment_instance_id = ?2
                ORDER BY witness_id DESC
                LIMIT 1
                "#,
        )
        .bind(&subject_id)
        .bind(&args.containment_instance_id)
        .fetch_optional(&pool)
        .await
        .map_err(|e| format!("failed to query debug_process_witnesses: {e}"))?,
    };

    let (worker_pid, worker_creation_time_100ns): (u32, u64) = match witness_row {
        Some(row) => {
            let pid: i64 = row.try_get("root_pid").map_err(|e| e.to_string())?;
            let ctime: i64 = row
                .try_get("creation_time_100ns")
                .map_err(|e| e.to_string())?;
            (
                u32::try_from(pid).unwrap_or(0),
                u64::try_from(ctime).unwrap_or(0),
            )
        }
        None => (0, 0),
    };

    let observed_at = now_unix_ms();
    let evidence_source = "watchdog_job_object";
    let quiescence_id = format!("q_{}_{}", args.containment_instance_id, observed_at);
    let digest = compute_quiescence_digest(
        &subject_id,
        &subject_kind,
        &args.containment_instance_id,
        args.owner_pid,
        args.owner_creation_time_100ns,
        watchdog_pid,
        watchdog_creation_time_100ns,
        worker_pid,
        worker_creation_time_100ns,
        evidence_source,
        observed_at,
    );

    let insert_build = matches!(&args.subject, WatchdogSubject::Build { .. });

    if insert_build {
        sqlx::query(
            r#"
            INSERT OR IGNORE INTO build_watchdog_quiescence (
                quiescence_id,
                build_id,
                step,
                containment_instance_id,
                owner_pid,
                owner_creation_time_100ns,
                watchdog_pid,
                watchdog_creation_time_100ns,
                worker_pid,
                worker_creation_time_100ns,
                active_processes,
                quiescence_proven,
                evidence_source,
                evidence_format_version,
                observed_at,
                evidence_digest
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, 1, ?11, 1, ?12, ?13)
            "#,
        )
        .bind(&quiescence_id)
        .bind(&subject_id)
        .bind(&subject_kind)
        .bind(&args.containment_instance_id)
        .bind(i64::from(args.owner_pid))
        .bind(i64::try_from(args.owner_creation_time_100ns).map_err(|e| e.to_string())?)
        .bind(i64::from(watchdog_pid))
        .bind(i64::try_from(watchdog_creation_time_100ns).map_err(|e| e.to_string())?)
        .bind(i64::from(worker_pid))
        .bind(i64::try_from(worker_creation_time_100ns).map_err(|e| e.to_string())?)
        .bind(evidence_source)
        .bind(observed_at)
        .bind(&digest)
        .execute(&pool)
        .await
        .map_err(|e| format!("failed to insert build_watchdog_quiescence: {e}"))?;
    } else {
        sqlx::query(
            r#"
            INSERT OR IGNORE INTO debug_watchdog_quiescence (
                quiescence_id,
                session_id,
                containment_instance_id,
                owner_pid,
                owner_creation_time_100ns,
                watchdog_pid,
                watchdog_creation_time_100ns,
                worker_pid,
                worker_creation_time_100ns,
                active_processes,
                quiescence_proven,
                evidence_source,
                evidence_format_version,
                observed_at,
                evidence_digest
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, 1, ?10, 1, ?11, ?12)
            "#,
        )
        .bind(&quiescence_id)
        .bind(&subject_id)
        .bind(&args.containment_instance_id)
        .bind(i64::from(args.owner_pid))
        .bind(i64::try_from(args.owner_creation_time_100ns).map_err(|e| e.to_string())?)
        .bind(i64::from(watchdog_pid))
        .bind(i64::try_from(watchdog_creation_time_100ns).map_err(|e| e.to_string())?)
        .bind(i64::from(worker_pid))
        .bind(i64::try_from(worker_creation_time_100ns).map_err(|e| e.to_string())?)
        .bind(evidence_source)
        .bind(observed_at)
        .bind(&digest)
        .execute(&pool)
        .await
        .map_err(|e| format!("failed to insert debug_watchdog_quiescence: {e}"))?;
    }

    pool.close().await;
    Ok(())
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use std::io::{BufRead, Write};
    use std::ptr::null_mut;

    type Handle = *mut c_void;
    type Bool = i32;

    const FALSE: Bool = 0;
    const WAIT_OBJECT_0: u32 = 0;
    const WAIT_TIMEOUT: u32 = 0x0000_0102;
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
        fn GetCurrentProcess() -> Handle;
        fn GetCurrentProcessId() -> u32;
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

    fn process_creation_time(handle: Handle) -> Result<u64, String> {
        let mut creation = FileTime::default();
        let mut exit = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        let ok = unsafe {
            GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) != FALSE
        };
        if !ok {
            return Err(format!(
                "GetProcessTimes failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(((creation.high as u64) << 32) | (creation.low as u64))
    }

    fn query_active_processes(job: Handle) -> Result<u32, String> {
        let mut info = BasicAccountingInformation::default();
        let ok = unsafe {
            QueryInformationJobObject(
                job,
                JOB_OBJECT_BASIC_ACCOUNTING_CLASS,
                (&mut info as *mut BasicAccountingInformation).cast(),
                std::mem::size_of::<BasicAccountingInformation>() as u32,
                null_mut(),
            ) != FALSE
        };
        if !ok {
            return Err(format!(
                "QueryInformationJobObject failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(info.active_processes)
    }

    pub(super) fn run(args: WatchdogArgs) -> Result<(), String> {
        let mut job = Some(OwnedHandle(args.job_handle as Handle));
        let owner = OwnedHandle(args.owner_handle as Handle);

        let observed_owner_ctime = process_creation_time(owner.0)?;
        if observed_owner_ctime != args.owner_creation_time_100ns {
            return Err(format!(
                "owner creation time mismatch: expected {}, got {observed_owner_ctime}",
                args.owner_creation_time_100ns
            ));
        }

        let job_ref = job.as_ref().expect("job handle initialized").0;
        let _initial_active = query_active_processes(job_ref)?;

        let watchdog_pid = unsafe { GetCurrentProcessId() };
        let watchdog_creation_time_100ns = process_creation_time(unsafe { GetCurrentProcess() })?;

        let ack = ReadinessAck {
            ready: true,
            watchdog_pid,
            watchdog_creation_time_100ns,
            containment_instance_id: args.containment_instance_id.clone(),
        };
        let ack_line = serde_json::to_string(&ack).map_err(|e| e.to_string())?;
        {
            let mut stdout = std::io::stdout().lock();
            writeln!(stdout, "{ack_line}").map_err(|e| e.to_string())?;
            stdout.flush().map_err(|e| e.to_string())?;
        }

        let shutdown_requested = Arc::new(AtomicBool::new(false));
        let shutdown_flag = Arc::clone(&shutdown_requested);
        std::thread::spawn(move || {
            let stdin = std::io::stdin();
            let mut line = String::new();
            let mut reader = stdin.lock();
            while let Ok(read) = reader.read_line(&mut line) {
                if read == 0 {
                    break;
                }
                if let Ok(signal) = serde_json::from_str::<ShutdownSignal>(line.trim())
                    && signal.shutdown
                {
                    shutdown_flag.store(true, Ordering::SeqCst);
                    break;
                }
                line.clear();
            }
        });

        fn ensure_job_quiescent_and_close(job: &mut Option<OwnedHandle>) -> Result<(), String> {
            if let Some(j) = job.as_ref() {
                let job_handle = j.0;
                if query_active_processes(job_handle)? > 0 {
                    let terminated = unsafe { TerminateJobObject(job_handle, 1) != FALSE };
                    if !terminated {
                        return Err(format!(
                            "TerminateJobObject on shutdown failed: {}",
                            std::io::Error::last_os_error()
                        ));
                    }
                    let deadline = Instant::now() + Duration::from_secs(30);
                    loop {
                        let active = query_active_processes(job_handle)?;
                        if active == 0 {
                            break;
                        }
                        if Instant::now() >= deadline {
                            return Err(format!(
                                "job containment did not reach zero active processes on shutdown (remaining={active})"
                            ));
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
            drop(job.take());
            Ok(())
        }

        loop {
            if shutdown_requested.load(Ordering::SeqCst) {
                return ensure_job_quiescent_and_close(&mut job);
            }
            let wait = unsafe { WaitForSingleObject(owner.0, 25) };
            match wait {
                WAIT_OBJECT_0 => break,
                WAIT_TIMEOUT => continue,
                other => {
                    return Err(format!(
                        "WaitForSingleObject(owner) failed ({other}): {}",
                        std::io::Error::last_os_error()
                    ));
                }
            }
        }

        // One final check in case graceful shutdown arrived simultaneously with owner normal exit.
        if shutdown_requested.load(Ordering::SeqCst) {
            return ensure_job_quiescent_and_close(&mut job);
        }

        let job_handle = job.as_ref().expect("job handle active").0;
        let terminated = unsafe { TerminateJobObject(job_handle, 1) != FALSE };
        if !terminated {
            return Err(format!(
                "TerminateJobObject failed: {}",
                std::io::Error::last_os_error()
            ));
        }

        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let active = query_active_processes(job_handle)?;
            if active == 0 {
                break;
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "job containment did not reach zero active processes before deadline (remaining={active})"
                ));
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        // Close Job Object handle before persisting quiescence evidence so admission is closed.
        drop(job.take());
        drop(owner);

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("failed to create runtime: {e}"))?;
        rt.block_on(persist_watchdog_quiescence(
            &args,
            watchdog_pid,
            watchdog_creation_time_100ns,
        ))
    }
}

#[cfg(not(windows))]
mod win {
    use super::*;
    pub(super) fn run(_args: WatchdogArgs) -> Result<(), String> {
        Err("macrovix-job-watchdog is only supported on Windows".to_string())
    }
}

fn main() {
    let args = match parse_args(std::env::args()) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("macrovix-job-watchdog argument error: {err}");
            std::process::exit(2);
        }
    };
    if let Err(err) = win::run(args) {
        eprintln!("macrovix-job-watchdog failure: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_standard_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn identifier_and_step_validation_rejects_traversal() {
        assert!(is_valid_identifier("bld_123-abc_XYZ"));
        assert!(!is_valid_identifier(""));
        assert!(!is_valid_identifier("../escape"));
        assert!(!is_valid_identifier("a b"));
        assert!(is_valid_step("restore"));
        assert!(is_valid_step("compile"));
        assert!(!is_valid_step("arbitrary"));
    }

    #[test]
    fn digest_is_deterministic_and_64_hex_chars() {
        let d1 = compute_quiescence_digest(
            "bld_1",
            "compile",
            "cnt_1",
            100,
            200,
            300,
            400,
            500,
            600,
            "watchdog_job_object",
            700,
        );
        let d2 = compute_quiescence_digest(
            "bld_1",
            "compile",
            "cnt_1",
            100,
            200,
            300,
            400,
            500,
            600,
            "watchdog_job_object",
            700,
        );
        assert_eq!(d1, d2);
        assert_eq!(d1.len(), 64);
    }
}
