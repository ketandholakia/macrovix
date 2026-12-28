//! Stage F2 `netcoredbg`-only production external debugger commands
//! (`debug_external_start`, `debug_external_command`), gated by `Scope::DebugExternal`
//! and `NETCOREDBG_DEBUGGER_ENABLED` (`DEBUGPY_DEBUGGER_ENABLED` remains `false`).

use crate::build_commands::{
    EXPECTED_WATCHDOG_SHA256, resolve_sqlite_db_path, resolve_watchdog_executable,
};
use crate::{BROKER_ACTOR, Studio, WORKSPACE};
use macrovix_database::execution::VerifiedDebugRecoveryEvidence;
use macrovix_database::sqlx;
use macrovix_execution_manager::csharp_build::validate_build_identifier;
use macrovix_execution_manager::external_debugger::{
    DEBUGPY_DEBUGGER_ENABLED, EXPECTED_NETCOREDBG_SHA256, ExternalDebuggerService,
    NETCOREDBG_DEBUGGER_ENABLED,
};
use macrovix_execution_manager::external_worker::{
    ContainedWorker, EXPECTED_DOTNET_EXE, JobTerminationHandle, ProcessExitVerification,
    WatchdogBinding, WatchdogConfig, WatchdogSubject, verify_and_lock_exe,
    verify_process_identity_exited,
};
use macrovix_execution_manager::runtime_consent::{
    normalize_workspace_rel_dll, normalize_workspace_rel_source_path, open_share_read_lock,
    reject_reparse_ancestors, verify_workspace_regular_file,
};
use macrovix_platform_core::WorkspaceTrust;
use macrovix_security::Scope;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

const MAX_ACTIVE_DEBUG_SESSIONS: usize = 2;
const MAX_DEBUG_ARTIFACT_BYTES: usize = 64 * 1024 * 1024;
const MAX_BREAKPOINTS_PER_REQUEST: usize = 64;
const MAX_DAP_RESPONSE_SKIP: usize = 64;
const DEFAULT_DAP_COMMAND_TIMEOUT_MS: u64 = 10_000;

struct ActiveDebugSession {
    project_id: String,
    project_root: PathBuf,
    artifact_full: PathBuf,
    dotnet_exe: PathBuf,
    generation: u64,
    seq: i64,
    timeout_ms: u64,
    worker: Option<ContainedWorker>,
    term_handle: JobTerminationHandle,
    _artifact_lock: File,
    active_frame_ids: BTreeSet<i64>,
    active_var_refs: BTreeSet<i64>,
    /// Durable F1-parity containment binding captured before the worker resumed.
    containment: Option<DebugContainmentEvidence>,
}

/// Containment evidence captured when the debug worker was dispatched under the
/// Job Object watchdog, mirroring the F1 build witness discipline.
#[derive(Debug, Clone)]
struct DebugContainmentEvidence {
    witness_id: Option<i64>,
    containment_instance_id: String,
    root_pid: u32,
    creation_time_100ns: u64,
    watchdog_binding: Option<WatchdogBinding>,
}

#[derive(Default)]
struct DebugManagerState {
    sessions: BTreeMap<String, Arc<Mutex<ActiveDebugSession>>>,
    proven_quiescent_sessions: BTreeSet<String>,
    spawn_attempts: AtomicUsize,
}

static DEBUG_STATE: std::sync::LazyLock<Mutex<DebugManagerState>> =
    std::sync::LazyLock::new(|| Mutex::new(DebugManagerState::default()));

#[derive(Debug, Clone)]
pub(crate) struct DebugRuntimePolicy {
    pub enabled: bool,
    pub netcoredbg_exe: PathBuf,
    pub expected_netcoredbg_sha256: String,
    pub dotnet_exe: PathBuf,
    pub dap_command_timeout_ms: u64,
}

impl DebugRuntimePolicy {
    fn production() -> Result<Self, &'static str> {
        Ok(Self {
            enabled: NETCOREDBG_DEBUGGER_ENABLED,
            netcoredbg_exe: installed_netcoredbg_exe()?,
            expected_netcoredbg_sha256: EXPECTED_NETCOREDBG_SHA256.to_string(),
            dotnet_exe: PathBuf::from(EXPECTED_DOTNET_EXE),
            dap_command_timeout_ms: DEFAULT_DAP_COMMAND_TIMEOUT_MS,
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugExternalStartInput {
    pub project_id: String,
    pub session_id: String,
    pub adapter: String,
    pub artifact_path: String,
    pub operator_confirmed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugExternalStartOutput {
    pub session_id: String,
    pub adapter: String,
    pub adapter_sha256: String,
    pub adapter_signed: bool,
    pub generation: u64,
    pub lifecycle: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugExternalCommandInput {
    pub session_id: String,
    pub generation: u64,
    pub action: String,
    pub thread_id: Option<i64>,
    pub frame_id: Option<i64>,
    pub variables_reference: Option<i64>,
    pub source_path: Option<String>,
    pub lines: Option<Vec<i64>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugExternalCommandOutput {
    pub session_id: String,
    pub action: String,
    pub generation: u64,
    pub lifecycle: String,
    pub message: String,
    pub dap_body: Option<serde_json::Value>,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn installed_netcoredbg_exe() -> Result<PathBuf, &'static str> {
    let local = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA unavailable.")?;
    Ok(
        PathBuf::from(local)
            .join(r"MacroVix\tools\netcoredbg-3.2.0-1092\netcoredbg\netcoredbg.exe"),
    )
}

async fn require_trusted_debug_grant(studio: &Studio, enabled: bool) -> Result<i64, &'static str> {
    if !enabled {
        return Err("External netcoredbg debugger is disabled.");
    }
    let known = studio
        .store
        .workspace_known(WORKSPACE)
        .await
        .map_err(|_| "Workspace state unavailable.")?;
    if !known {
        return Err("Workspace is not registered.");
    }
    let trust = studio
        .store
        .trust(WORKSPACE)
        .await
        .map_err(|_| "Workspace trust unavailable.")?;
    if trust != WorkspaceTrust::Trusted {
        return Err("Restricted workspaces cannot launch external debuggers.");
    }
    let Some((grant_id, _)) = studio
        .store
        .active_grant_with_id(
            BROKER_ACTOR,
            WORKSPACE,
            Scope::DebugExternal,
            SystemTime::now(),
        )
        .await
        .map_err(|_| "Debug authorization unavailable.")?
    else {
        return Err("A live debug_external grant is required.");
    };
    Ok(grant_id)
}

async fn ensure_no_unresolved_debug_recovery(studio: &Studio) -> Result<(), &'static str> {
    let unresolved = studio
        .store
        .unresolved_debug_recovery_sessions(WORKSPACE)
        .await
        .map_err(|_| "External debug recovery state unavailable.")?;
    if !unresolved.is_empty() {
        return Err(
            "External debugging blocked until unresolved debug session recovery is reconciled.",
        );
    }
    Ok(())
}

pub(crate) async fn debug_external_start_inner(
    studio: &Studio,
    request: DebugExternalStartInput,
    policy: &DebugRuntimePolicy,
) -> Result<DebugExternalStartOutput, &'static str> {
    if !policy.enabled {
        return Err("External netcoredbg debugger is disabled.");
    }
    if !request.operator_confirmed {
        return Err("Explicit debug confirmation is required.");
    }
    if request.adapter == "debugpy" && !DEBUGPY_DEBUGGER_ENABLED {
        return Err("Production debugpy is disabled pending internal transport authentication.");
    }
    if request.adapter != "netcoredbg" {
        return Err("Only qualified netcoredbg adapter is supported.");
    }
    validate_build_identifier(&request.session_id)?;
    let grant_id = require_trusted_debug_grant(studio, policy.enabled).await?;
    ensure_no_unresolved_debug_recovery(studio).await?;

    {
        let st = DEBUG_STATE.lock().await;
        if st.sessions.len() >= MAX_ACTIVE_DEBUG_SESSIONS {
            return Err("Maximum concurrent external debug sessions (2) reached.");
        }
        if st.sessions.contains_key(&request.session_id) {
            return Err("Duplicate active debug session identifier.");
        }
    }

    let project_root = {
        let services = studio.workbench_services.lock().await;
        let svc = services
            .get(&request.project_id)
            .ok_or("Project is not open.")?;
        svc.workspace_root().to_path_buf()
    };
    reject_reparse_ancestors(&project_root).map_err(|_| "Unsafe reparse point in project root.")?;
    let canonical_root =
        std::fs::canonicalize(&project_root).map_err(|_| "Project root does not exist.")?;

    let normalized_rel = normalize_workspace_rel_dll(&request.artifact_path)?;
    let artifact_candidate = canonical_root.join(normalized_rel.replace('/', "\\"));
    let (canonical_artifact, _, artifact_sha) = verify_workspace_regular_file(
        &canonical_root,
        &artifact_candidate,
        MAX_DEBUG_ARTIFACT_BYTES,
    )?;
    let artifact_lock = open_share_read_lock(&canonical_artifact)
        .map_err(|_| "Failed to lock target .NET assembly.")?;

    // Hold FILE_SHARE_READ lock + hard-link + SHA-256 verification continuously across spawn.
    let netcoredbg_lock = verify_and_lock_exe(
        &policy.netcoredbg_exe,
        &policy.expected_netcoredbg_sha256,
        "netcoredbg.exe",
    )
    .map_err(|_| "netcoredbg.exe unavailable, tampered, or unsafe.")?;

    let now = now_ms();
    sqlx::query(
        "INSERT INTO external_debug_sessions(session_id, actor, workspace_id, project_id, grant_id, adapter, adapter_sha256, artifact_path, artifact_sha256, source_revision, generation, lifecycle, recovery_required, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, 'netcoredbg', ?, ?, ?, ?, 1, 'starting', 0, ?, ?)",
    )
    .bind(&request.session_id)
    .bind(BROKER_ACTOR)
    .bind(WORKSPACE)
    .bind(&request.project_id)
    .bind(grant_id)
    .bind(&policy.expected_netcoredbg_sha256)
    .bind(&normalized_rel)
    .bind(&artifact_sha)
    .bind(&artifact_sha)
    .bind(now)
    .bind(now)
    .execute(studio.store.pool_handle())
    .await
    .map_err(|_| "Could not persist debug launch intent (duplicate or invalid session).")?;

    {
        let st = DEBUG_STATE.lock().await;
        st.spawn_attempts.fetch_add(1, Ordering::AcqRel);
    }

    let cmd_line = format!(
        "\"{}\" --interpreter=vscode",
        policy.netcoredbg_exe.display()
    );

    // F1-parity containment: the Job Object watchdog must be spawned and verified before
    // any netcoredbg process is created. Watchdog resolution or spawn failure fails closed
    // before dispatch (no worker process ever exists, so no recovery block is required).
    let db_path = resolve_sqlite_db_path(studio.store.pool_handle())
        .await
        .map_err(|_| "Persistent database file path required for Job Object watchdog.")?;
    let wd_exe = resolve_watchdog_executable()
        .map_err(|_| "Trusted watchdog companion binary unavailable for debug containment.")?;
    let wd_cfg = WatchdogConfig {
        executable: wd_exe,
        expected_sha256: EXPECTED_WATCHDOG_SHA256.to_string(),
        subject: WatchdogSubject::Debug {
            session_id: request.session_id.clone(),
        },
        containment_instance_id: format!("cnt_dbg_{}", request.session_id),
        db_path,
    };
    let cid_session = wd_cfg.containment_instance_id.clone();
    let root_for_spawn = canonical_root.clone();
    let artifact_for_spawn = canonical_artifact.clone();

    let worker_created = Arc::new(AtomicBool::new(false));
    let witness_id_cell = Arc::new(std::sync::atomic::AtomicI64::new(0));
    let root_pid_cell = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let ctime_cell = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let binding_cell = Arc::new(std::sync::OnceLock::<WatchdogBinding>::new());
    let store_for_hook = studio.store.clone();
    let session_for_hook = request.session_id.clone();
    let cid_for_hook = wd_cfg.containment_instance_id.clone();
    let rt_hook = tokio::runtime::Handle::current();
    let created_flag = Arc::clone(&worker_created);
    let witness_cell = Arc::clone(&witness_id_cell);
    let root_cell = Arc::clone(&root_pid_cell);
    let ctime_cell2 = Arc::clone(&ctime_cell);
    let binding_cell2 = Arc::clone(&binding_cell);
    let netcoredbg_exe = policy.netcoredbg_exe.clone();
    let netcoredbg_sha = policy.expected_netcoredbg_sha256.clone();

    let spawned = tokio::task::spawn_blocking(move || {
        ContainedWorker::spawn_verified_with_watchdog(
            &netcoredbg_exe,
            &netcoredbg_sha,
            &artifact_for_spawn,
            Some(&artifact_sha),
            &cmd_line,
            &root_for_spawn,
            8,
            512 * 1024 * 1024,
            &[],
            Some(&wd_cfg),
            move |pid, ctime, wd| {
                // A suspended netcoredbg process now exists inside the Job Object.
                created_flag.store(true, Ordering::Release);
                let containment = wd.ok_or("watchdog binding missing for debug witness")?;
                root_cell.store(pid, Ordering::Release);
                ctime_cell2.store(ctime, Ordering::Release);
                let _ = binding_cell2.set(containment.clone());
                // Persist the durable process witness before the worker ever runs.
                let wid = rt_hook
                    .block_on(async {
                        store_for_hook
                            .record_debug_process_witness(
                                &session_for_hook,
                                pid,
                                ctime,
                                &cid_for_hook,
                                containment.watchdog_pid,
                                containment.watchdog_creation_time_100ns,
                                now_ms(),
                            )
                            .await
                    })
                    .map_err(|e| format!("Failed to persist debug process witness: {e}"))?;
                witness_cell.store(wid, Ordering::Release);
                Ok(())
            },
        )
    })
    .await;

    let worker = match spawned {
        Ok(Ok(w)) => {
            drop(netcoredbg_lock);
            w
        }
        Ok(Err(_spawn_err)) => {
            drop(netcoredbg_lock);
            if worker_created.load(Ordering::Acquire) {
                // A suspended netcoredbg process was created and terminated by the
                // containment error path; fail closed as possibly dispatched.
                let _ = studio
                    .store
                    .update_external_debug_session_state(
                        &request.session_id,
                        WORKSPACE,
                        BROKER_ACTOR,
                        "unknown",
                        1,
                        true,
                        now_ms(),
                    )
                    .await;
                return Err(
                    "Failed to dispatch contained netcoredbg.exe with watchdog containment.",
                );
            }
            // Watchdog spawn/verification or process creation failed before any
            // netcoredbg process existed; no dispatch occurred.
            let _ = studio
                .store
                .update_external_debug_session_state(
                    &request.session_id,
                    WORKSPACE,
                    BROKER_ACTOR,
                    "terminated",
                    1,
                    false,
                    now_ms(),
                )
                .await;
            return Err("Failed to spawn contained netcoredbg.exe with watchdog containment.");
        }
        Err(_) => {
            drop(netcoredbg_lock);
            // Containment task panicked; treat as possibly dispatched (fail closed).
            let _ = studio
                .store
                .update_external_debug_session_state(
                    &request.session_id,
                    WORKSPACE,
                    BROKER_ACTOR,
                    "unknown",
                    1,
                    true,
                    now_ms(),
                )
                .await;
            return Err("Debug containment task failed unexpectedly.");
        }
    };

    let Ok(term_handle) = worker.termination_handle() else {
        let witness = worker.terminate_and_prove_quiescence(1, Duration::from_secs(3));
        finalize_debug_witness_and_quiescence(
            studio,
            &request.session_id,
            &DebugContainmentEvidence {
                witness_id: read_witness_cell(&witness_id_cell),
                containment_instance_id: cid_session.clone(),
                root_pid: root_pid_cell.load(Ordering::Acquire),
                creation_time_100ns: ctime_cell.load(Ordering::Acquire),
                watchdog_binding: binding_cell.get().cloned(),
            },
            Some(i64::from(witness.exit_code)),
            witness.quiescence_proven && witness.remaining_active_processes == 0,
            Some(witness.remaining_active_processes),
        )
        .await;
        let _ = studio
            .store
            .update_external_debug_session_state(
                &request.session_id,
                WORKSPACE,
                BROKER_ACTOR,
                "unknown",
                1,
                !witness.quiescence_proven,
                now_ms(),
            )
            .await;
        return Err("Failed to acquire Job Object termination handle for netcoredbg.");
    };

    let containment_evidence = DebugContainmentEvidence {
        witness_id: read_witness_cell(&witness_id_cell),
        containment_instance_id: cid_session,
        root_pid: root_pid_cell.load(Ordering::Acquire),
        creation_time_100ns: ctime_cell.load(Ordering::Acquire),
        watchdog_binding: binding_cell.get().cloned(),
    };

    let timeout_ms = policy.dap_command_timeout_ms.clamp(250, 30_000);
    let session_arc = Arc::new(Mutex::new(ActiveDebugSession {
        project_id: request.project_id,
        project_root: canonical_root,
        artifact_full: canonical_artifact,
        dotnet_exe: policy.dotnet_exe.clone(),
        generation: 1,
        seq: 1,
        timeout_ms,
        worker: Some(worker),
        term_handle,
        _artifact_lock: artifact_lock,
        active_frame_ids: BTreeSet::new(),
        active_var_refs: BTreeSet::new(),
        containment: Some(containment_evidence),
    }));

    {
        let mut st = DEBUG_STATE.lock().await;
        if st.sessions.len() >= MAX_ACTIVE_DEBUG_SESSIONS
            || st.sessions.contains_key(&request.session_id)
        {
            drop(st);
            if let Some(w) = session_arc.lock().await.worker.take() {
                let witness = w.terminate_and_prove_quiescence(1, Duration::from_secs(3));
                if let Some(containment) = session_arc.lock().await.containment.clone() {
                    finalize_debug_witness_and_quiescence(
                        studio,
                        &request.session_id,
                        &containment,
                        Some(i64::from(witness.exit_code)),
                        witness.quiescence_proven && witness.remaining_active_processes == 0,
                        Some(witness.remaining_active_processes),
                    )
                    .await;
                }
                let _ = studio
                    .store
                    .update_external_debug_session_state(
                        &request.session_id,
                        WORKSPACE,
                        BROKER_ACTOR,
                        "terminated",
                        1,
                        !witness.quiescence_proven,
                        now_ms(),
                    )
                    .await;
            }
            return Err("Concurrent debug session limit or duplicate session detected.");
        }
        st.sessions.insert(request.session_id.clone(), session_arc);
    }

    Ok(DebugExternalStartOutput {
        session_id: request.session_id,
        adapter: "netcoredbg".to_string(),
        adapter_sha256: policy.expected_netcoredbg_sha256.clone(),
        adapter_signed: false,
        generation: 1,
        lifecycle: "starting".to_string(),
    })
}

#[tauri::command]
pub async fn debug_external_start(
    studio: tauri::State<'_, Studio>,
    request: DebugExternalStartInput,
) -> Result<DebugExternalStartOutput, &'static str> {
    if !NETCOREDBG_DEBUGGER_ENABLED {
        return Err("External netcoredbg debugger is disabled.");
    }
    let policy = DebugRuntimePolicy::production()?;
    debug_external_start_inner(&studio, request, &policy).await
}

fn build_dap_arguments(
    sess: &ActiveDebugSession,
    request: &DebugExternalCommandInput,
) -> Result<serde_json::Value, &'static str> {
    match request.action.as_str() {
        "initialize" => Ok(serde_json::json!({
            "adapterID": "coreclr",
            "linesStartAt1": true,
            "columnsStartAt1": true,
            "pathFormat": "path"
        })),
        "launch" => Ok(serde_json::json!({
            "name": "MacroVix.NetCoreDbg",
            "type": "coreclr",
            "request": "launch",
            "program": sess.dotnet_exe.to_string_lossy(),
            "args": [sess.artifact_full.to_string_lossy()],
            "cwd": sess.project_root.to_string_lossy(),
            "stopAtEntry": true
        })),
        "setBreakpoints" => {
            let rel_source = match request.source_path.as_deref() {
                Some(raw) => {
                    let norm = normalize_workspace_rel_source_path(raw)?;
                    let full = sess.project_root.join(norm.replace('/', "\\"));
                    reject_reparse_ancestors(&full)
                        .map_err(|_| "Unsafe reparse point in breakpoint source path.")?;
                    let canonical = std::fs::canonicalize(&full)
                        .map_err(|_| "Breakpoint source file does not exist.")?;
                    if !canonical.starts_with(&sess.project_root) {
                        return Err("Breakpoint source path escapes project root.");
                    }
                    canonical.to_string_lossy().to_string()
                }
                None => sess
                    .project_root
                    .join("Program.cs")
                    .to_string_lossy()
                    .to_string(),
            };
            let lines = request.lines.as_deref().unwrap_or(&[]);
            if lines.len() > MAX_BREAKPOINTS_PER_REQUEST {
                return Err("Too many breakpoints in single request (max 64).");
            }
            if lines.iter().any(|&l| l <= 0) {
                return Err("Breakpoint line numbers must be positive.");
            }
            let bps: Vec<_> = lines
                .iter()
                .map(|l| serde_json::json!({ "line": l }))
                .collect();
            Ok(serde_json::json!({ "source": { "path": rel_source }, "breakpoints": bps }))
        }
        "configurationDone" => Ok(serde_json::json!({})),
        "continue" | "pause" | "next" | "stepIn" | "stepOut" | "stackTrace" => {
            Ok(serde_json::json!({ "threadId": request.thread_id.unwrap_or(1) }))
        }
        "scopes" => Ok(serde_json::json!({ "frameId": request.frame_id.unwrap_or(0) })),
        "variables" => Ok(serde_json::json!({
            "variablesReference": request.variables_reference.unwrap_or(0)
        })),
        "terminate" | "disconnect" => Ok(serde_json::json!({ "terminateDebuggee": true })),
        _ => Err("Unsupported or arbitrary DAP command rejected."),
    }
}

enum DapExchangeOutcome {
    Success(ContainedWorker, serde_json::Value),
    Failure(Option<ContainedWorker>, &'static str),
}

async fn run_bounded_dap_exchange(
    mut worker: ContainedWorker,
    term_handle: JobTerminationHandle,
    seq: i64,
    command: String,
    arguments: serde_json::Value,
    timeout_ms: u64,
) -> DapExchangeOutcome {
    let payload = serde_json::json!({
        "seq": seq,
        "type": "request",
        "command": command,
        "arguments": arguments
    })
    .to_string();

    let mut join = tokio::task::spawn_blocking(move || {
        let res = worker
            .send_dap_request_raw(&payload)
            .and_then(|()| worker.read_dap_response_for_seq(seq, MAX_DAP_RESPONSE_SKIP));
        (worker, res)
    });

    match tokio::time::timeout(Duration::from_millis(timeout_ms), &mut join).await {
        Ok(Ok((w, Ok(resp)))) => DapExchangeOutcome::Success(w, resp),
        Ok(Ok((w, Err(_)))) => DapExchangeOutcome::Failure(
            Some(w),
            "DAP adapter closed stdout or returned an invalid response.",
        ),
        Ok(Err(_)) => DapExchangeOutcome::Failure(None, "DAP worker task panicked."),
        Err(_) => {
            // Forcibly terminate the Job Object so the blocking pipe read receives EOF
            // and the spawn_blocking worker thread exits instead of leaking.
            let _ = term_handle.terminate(1);
            let recovered_worker = match tokio::time::timeout(Duration::from_secs(2), join).await {
                Ok(Ok((w, _))) => Some(w),
                _ => None,
            };
            DapExchangeOutcome::Failure(
                recovered_worker,
                "DAP command timed out; debug session terminated.",
            )
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn finalize_aborted_debug_session(
    studio: &Studio,
    session_id: &str,
    generation: u64,
    worker_opt: Option<ContainedWorker>,
    term_handle: &JobTerminationHandle,
    lifecycle: &str,
    force_recovery_required: bool,
    containment: Option<&DebugContainmentEvidence>,
) {
    {
        let mut st = DEBUG_STATE.lock().await;
        st.sessions.remove(session_id);
    }
    let (quiescence_proven, witness) = match worker_opt {
        Some(w) => {
            let witness = w.terminate_and_prove_quiescence(1, Duration::from_secs(3));
            let proven = witness.quiescence_proven && witness.remaining_active_processes == 0;
            (proven, Some(witness))
        }
        None => {
            let _ = term_handle.terminate(1);
            let remaining = term_handle.active_processes().unwrap_or(1);
            let proven = remaining == 0;
            (proven, None)
        }
    };
    if quiescence_proven {
        let mut st = DEBUG_STATE.lock().await;
        st.proven_quiescent_sessions.insert(session_id.to_string());
    }
    if let Some(containment) = containment {
        let (exit_code, remaining) = match &witness {
            Some(w) => (
                Some(i64::from(w.exit_code)),
                Some(w.remaining_active_processes),
            ),
            None => (None, quiescence_proven.then_some(0u32)),
        };
        finalize_debug_witness_and_quiescence(
            studio,
            session_id,
            containment,
            exit_code,
            quiescence_proven,
            remaining,
        )
        .await;
    }
    let recovery_required = force_recovery_required || !quiescence_proven;
    let _ = studio
        .store
        .update_external_debug_session_state(
            session_id,
            WORKSPACE,
            BROKER_ACTOR,
            lifecycle,
            generation as i64,
            recovery_required,
            now_ms(),
        )
        .await;
}

/// Finalize the durable debug process witness and, when quiescence is proven,
/// record the live Job Object quiescence evidence (F1 `on_worker_exited` parity).
async fn finalize_debug_witness_and_quiescence(
    studio: &Studio,
    session_id: &str,
    containment: &DebugContainmentEvidence,
    exit_code: Option<i64>,
    quiescence_proven: bool,
    remaining_active_processes: Option<u32>,
) {
    let observed_at = now_ms();
    if let Some(witness_id) = containment.witness_id {
        let _ = studio
            .store
            .finalize_debug_process_witness(
                witness_id,
                observed_at,
                exit_code,
                quiescence_proven,
                remaining_active_processes,
            )
            .await;
    }
    if quiescence_proven
        && remaining_active_processes == Some(0)
        && let Some(wb) = &containment.watchdog_binding
    {
        let _ = studio
            .store
            .record_live_debug_job_object_quiescence(
                session_id,
                &containment.containment_instance_id,
                wb.owner_pid,
                wb.owner_creation_time_100ns,
                wb.watchdog_pid,
                wb.watchdog_creation_time_100ns,
                containment.root_pid,
                containment.creation_time_100ns,
                observed_at,
            )
            .await;
    }
}

fn read_witness_cell(cell: &std::sync::atomic::AtomicI64) -> Option<i64> {
    let raw = cell.load(Ordering::Acquire);
    (raw != 0).then_some(raw)
}

pub(crate) async fn debug_external_command_inner(
    studio: &Studio,
    request: DebugExternalCommandInput,
    policy: &DebugRuntimePolicy,
) -> Result<DebugExternalCommandOutput, &'static str> {
    ExternalDebuggerService::validate_dap_command_allowed(&request.action)?;
    validate_build_identifier(&request.session_id)?;
    let _grant_id = require_trusted_debug_grant(studio, policy.enabled).await?;

    let sess_arc = {
        let st = DEBUG_STATE.lock().await;
        st.sessions
            .get(&request.session_id)
            .cloned()
            .ok_or("Unknown or terminated debug session.")?
    };

    let mut sess = sess_arc.lock().await;
    if sess.generation != request.generation {
        return Err("Stale debug session generation.");
    }
    if let Some(fid) = request.frame_id
        && !sess.active_frame_ids.contains(&fid)
    {
        return Err("Stale or unowned frameId.");
    }
    if let Some(vref) = request.variables_reference
        && !sess.active_var_refs.contains(&vref)
    {
        return Err("Stale or unowned variablesReference.");
    }
    let _ = &sess.project_id;

    let args = build_dap_arguments(&sess, &request)?;
    let seq = sess.seq;
    sess.seq += 1;
    let term_handle = sess.term_handle.clone();
    let timeout_ms = sess.timeout_ms;
    let session_gen = sess.generation;

    let worker = sess
        .worker
        .take()
        .ok_or("Debug worker is no longer active.")?;

    if request.action == "terminate" || request.action == "disconnect" {
        let exchange_res = run_bounded_dap_exchange(
            worker,
            term_handle.clone(),
            seq,
            request.action.clone(),
            args,
            timeout_ms.min(2_000),
        )
        .await;
        let recovered_worker = match exchange_res {
            DapExchangeOutcome::Success(w, _) => Some(w),
            DapExchangeOutcome::Failure(w_opt, _) => w_opt,
        };
        let containment = sess.containment.clone();
        drop(sess);
        finalize_aborted_debug_session(
            studio,
            &request.session_id,
            session_gen,
            recovered_worker,
            &term_handle,
            "terminated",
            false,
            containment.as_ref(),
        )
        .await;
        let persisted = studio
            .store
            .get_external_debug_session(&request.session_id)
            .await
            .map_err(|_| "Could not read persisted debug session termination.")?
            .ok_or("Persisted debug session missing.")?;
        if persisted.recovery_required {
            return Err(
                "Debug session terminated but quiescence could not be proven; recovery required.",
            );
        }
        return Ok(DebugExternalCommandOutput {
            session_id: request.session_id,
            action: request.action,
            generation: session_gen,
            lifecycle: "terminated".to_string(),
            message: "netcoredbg session terminated.".to_string(),
            dap_body: None,
        });
    }

    let (worker, resp) = match run_bounded_dap_exchange(
        worker,
        term_handle.clone(),
        seq,
        request.action.clone(),
        args,
        timeout_ms,
    )
    .await
    {
        DapExchangeOutcome::Success(w, resp) => (w, resp),
        DapExchangeOutcome::Failure(recovered_worker, err_msg) => {
            let containment = sess.containment.clone();
            drop(sess);
            finalize_aborted_debug_session(
                studio,
                &request.session_id,
                session_gen,
                recovered_worker,
                &term_handle,
                "unknown",
                true,
                containment.as_ref(),
            )
            .await;
            return Err(err_msg);
        }
    };

    sess.worker = Some(worker);
    let mut lifecycle = "running".to_string();
    let mut dap_body: Option<serde_json::Value> = None;

    if let Some(body) = resp.get("body") {
        if request.action == "stackTrace"
            && let Some(frames) = body.get("stackFrames").and_then(|v| v.as_array())
        {
            for f in frames {
                if let Some(id) = f.get("id").and_then(|x| x.as_i64()) {
                    sess.active_frame_ids.insert(id);
                }
            }
        }
        if request.action == "scopes"
            && let Some(scopes) = body.get("scopes").and_then(|v| v.as_array())
        {
            for s in scopes {
                if let Some(vr) = s.get("variablesReference").and_then(|x| x.as_i64())
                    && vr > 0
                {
                    sess.active_var_refs.insert(vr);
                }
            }
        }
        dap_body = Some(body.clone());
    }

    match request.action.as_str() {
        "continue" | "next" | "stepIn" | "stepOut" => {
            sess.generation += 1;
            sess.active_frame_ids.clear();
            sess.active_var_refs.clear();
        }
        "pause" | "setBreakpoints" | "stackTrace" | "scopes" | "variables" => {
            lifecycle = "paused".to_string();
        }
        _ => {}
    }

    let next_generation = sess.generation;
    drop(sess);

    studio
        .store
        .update_external_debug_session_state(
            &request.session_id,
            WORKSPACE,
            BROKER_ACTOR,
            &lifecycle,
            next_generation as i64,
            false,
            now_ms(),
        )
        .await
        .map_err(|_| "Could not persist debug session state.")?;

    Ok(DebugExternalCommandOutput {
        session_id: request.session_id,
        action: request.action,
        generation: next_generation,
        lifecycle,
        message: "DAP command executed on netcoredbg.".to_string(),
        dap_body,
    })
}

#[tauri::command]
pub async fn debug_external_command(
    studio: tauri::State<'_, Studio>,
    request: DebugExternalCommandInput,
) -> Result<DebugExternalCommandOutput, &'static str> {
    if !NETCOREDBG_DEBUGGER_ENABLED {
        return Err("External netcoredbg debugger is disabled.");
    }
    let policy = DebugRuntimePolicy::production()?;
    debug_external_command_inner(&studio, request, &policy).await
}

/// F1-parity operator recovery resolution for interrupted external debug
/// sessions (ADR-047 §7 evidence rules). Deliberately NOT gated on
/// `NETCOREDBG_DEBUGGER_ENABLED`: cleanup must remain possible after the
/// dispatch feature is disabled, mirroring `build_workspace_resolve_recovery`.
#[tauri::command]
pub async fn debug_external_resolve_recovery(
    studio: tauri::State<'_, Studio>,
    request: DebugExternalResolveRecoveryInput,
) -> Result<DebugExternalResolveRecoveryOutput, &'static str> {
    resolve_external_debug_recovery_inner(
        &studio,
        &request.project_id,
        &request.session_id,
        request.operator_confirmed,
    )
    .await?;
    let resolution = studio
        .store
        .get_debug_recovery_resolution(&request.session_id)
        .await
        .map_err(|_| "Debug recovery resolution record unavailable.")?
        .ok_or("Debug recovery resolution record missing.")?;
    Ok(DebugExternalResolveRecoveryOutput {
        session_id: request.session_id,
        resolved: true,
        evidence_kind: resolution.evidence_kind,
        evidence_digest: resolution.evidence_digest,
        resolved_at: resolution.resolved_at,
    })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugExternalResolveRecoveryInput {
    pub project_id: String,
    pub session_id: String,
    pub operator_confirmed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugExternalResolveRecoveryOutput {
    pub session_id: String,
    pub resolved: bool,
    pub evidence_kind: String,
    pub evidence_digest: String,
    pub resolved_at: i64,
}

pub(crate) async fn resolve_external_debug_recovery_inner(
    studio: &Studio,
    project_id: &str,
    session_id: &str,
    operator_confirmed: bool,
) -> Result<(), &'static str> {
    if !operator_confirmed {
        return Err("Explicit operator debug recovery confirmation is required.");
    }
    validate_build_identifier(session_id)?;
    let _grant_id = require_trusted_debug_grant(studio, true).await?;
    {
        let services = studio.workbench_services.lock().await;
        if !services.contains_key(project_id) {
            return Err("Project is not open in this workspace.");
        }
    }
    let has_quiescence_witness = {
        let st = DEBUG_STATE.lock().await;
        if st.sessions.contains_key(session_id) {
            return Err("Cannot resolve recovery while debug session is still active.");
        }
        st.proven_quiescent_sessions.contains(session_id)
    };
    let row = studio
        .store
        .get_external_debug_session(session_id)
        .await
        .map_err(|_| "Debug session record unavailable.")?
        .ok_or("Debug session record not found.")?;
    if row.workspace_id != WORKSPACE || row.project_id != project_id || row.actor != BROKER_ACTOR {
        return Err("Debug session does not belong to active workspace, project, or actor.");
    }
    let now = now_ms();
    let resolution_id = format!("dres_{session_id}");
    let evidence = if has_quiescence_witness {
        VerifiedDebugRecoveryEvidence::from_job_object_quiescence(
            resolution_id,
            row.session_id.clone(),
            row.workspace_id.clone(),
            row.project_id.clone(),
            0,
            true,
            now,
        )
        .map_err(|_| "Debug recovery evidence construction failed.")?
    } else {
        // Cross-restart durable evidence: every dispatched containment instance must have
        // a matching append-only watchdog quiescence record and verified OS exit for both
        // the root worker and the watchdog companion.
        let witnesses = studio
            .store
            .list_debug_process_witnesses(&row.session_id)
            .await
            .map_err(|_| "Debug process witnesses unavailable.")?;
        if witnesses.is_empty() {
            return Err("Cannot resolve recovery without verified Job Object quiescence witness.");
        }
        let quiescence = studio
            .store
            .list_debug_watchdog_quiescence(&row.session_id)
            .await
            .map_err(|_| "Debug watchdog quiescence records unavailable.")?;
        for w in &witnesses {
            let Some(q) = quiescence.iter().find(|q| {
                q.session_id == row.session_id
                    && q.containment_instance_id == w.containment_instance_id
                    && q.quiescence_proven
                    && q.active_processes == 0
                    && (q.evidence_source == "live_job_object"
                        || q.evidence_source == "watchdog_job_object")
                    && q.worker_pid == w.root_pid
                    && q.worker_creation_time_100ns == w.creation_time_100ns
            }) else {
                return Err(
                    "Cannot resolve recovery: dispatched containment instance lacks verified Job Object quiescence evidence.",
                );
            };
            for (pid, ctime) in [
                (w.root_pid, w.creation_time_100ns),
                (q.watchdog_pid, q.watchdog_creation_time_100ns),
            ] {
                match verify_process_identity_exited(pid, ctime) {
                    Ok(ProcessExitVerification::Exited { .. })
                    | Ok(ProcessExitVerification::NotFound) => {}
                    Ok(ProcessExitVerification::PidReused { .. }) => {
                        return Err(
                            "Cannot resolve recovery: process identity was reused; exit cannot be verified.",
                        );
                    }
                    Ok(ProcessExitVerification::StillActive) => {
                        return Err(
                            "Cannot resolve recovery: contained debug process is still active.",
                        );
                    }
                    Err(_) => return Err("Debug process exit verification failed."),
                }
            }
        }
        let last = witnesses.last().expect("witnesses verified non-empty");
        VerifiedDebugRecoveryEvidence::from_watchdog_quiescence(
            resolution_id,
            row.session_id.clone(),
            row.workspace_id.clone(),
            row.project_id.clone(),
            last.root_pid,
            last.creation_time_100ns,
            &quiescence,
            now,
        )
        .map_err(|_| "Durable debug recovery evidence construction failed.")?
    };
    studio
        .store
        .resolve_external_debug_recovery(&evidence, BROKER_ACTOR, now)
        .await
        .map_err(|_| "Could not persist debug recovery resolution.")?;
    let mut st = DEBUG_STATE.lock().await;
    st.proven_quiescent_sessions.remove(session_id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution_commands::tests::{disposable_studio, run_disposable_test};
    use macrovix_execution_manager::external_worker::sha256_hex_file;

    static DEBUG_STATE_TEST_LOCK: std::sync::LazyLock<tokio::sync::Mutex<()>> =
        std::sync::LazyLock::new(|| tokio::sync::Mutex::new(()));

    struct DebugStateGuard(Option<tokio::sync::MutexGuard<'static, ()>>);
    impl Drop for DebugStateGuard {
        fn drop(&mut self) {
            if let Ok(mut st) = DEBUG_STATE.try_lock() {
                st.sessions.clear();
                st.proven_quiescent_sessions.clear();
            }
            self.0.take();
        }
    }

    async fn exclusive_debug_state() -> DebugStateGuard {
        let g = DEBUG_STATE_TEST_LOCK.lock().await;
        if let Ok(mut st) = DEBUG_STATE.try_lock() {
            st.sessions.clear();
            st.proven_quiescent_sessions.clear();
        }
        DebugStateGuard(Some(g))
    }

    fn dap_probe_helper_exe() -> PathBuf {
        let exe = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join(r"target\debug\examples\dap_probe_helper.exe");
        assert!(
            exe.is_file(),
            "Build dap_probe_helper first: cargo build -p macrovix-execution-manager --example dap_probe_helper"
        );
        exe
    }

    fn copy_unlinked_dap_probe_helper(dir: &std::path::Path) -> PathBuf {
        let src = dap_probe_helper_exe();
        let dst = dir.join("dap_probe_helper.exe");
        std::fs::copy(&src, &dst).unwrap();
        dst
    }

    fn write_dummy_dll(project_root: &std::path::Path, rel: &str) -> PathBuf {
        let full = project_root.join(rel.replace('/', "\\"));
        if let Some(p) = full.parent() {
            std::fs::create_dir_all(p).unwrap();
        }
        std::fs::write(&full, b"MZ_DUMMY_NET_ASSEMBLY").unwrap();
        full
    }

    #[test]
    fn f2_production_gate_remains_disabled_and_denials_spawn_zero_processes() {
        run_disposable_test(|res| async move {
            let _guard = exclusive_debug_state().await;
            let (studio, dir, proj_id) = disposable_studio("f2_denials").await;
            res.own_dir(dir.clone());
            res.own_pool(studio.store.pool_handle());

            let proj_root = {
                let svcs = studio.workbench_services.lock().await;
                svcs.get(&proj_id).unwrap().workspace_root().to_path_buf()
            };
            write_dummy_dll(&proj_root, "bin/App.dll");
            let orig_dll = write_dummy_dll(&proj_root, "bin/Orig.dll");
            let linked_dll = proj_root.join("bin/LinkedApp.dll");
            std::fs::hard_link(&orig_dll, &linked_dll).unwrap();
            std::fs::write(proj_root.join("Program.cs"), "Console.WriteLine(1);\n").unwrap();

            let helper_linked = dap_probe_helper_exe();
            let helper = copy_unlinked_dap_probe_helper(&dir);
            let helper_sha = sha256_hex_file(&helper).unwrap();
            let before_spawns = DEBUG_STATE
                .lock()
                .await
                .spawn_attempts
                .load(Ordering::Acquire);

            // 1. Production feature gate is disabled by default.
            let disabled_policy = DebugRuntimePolicy {
                enabled: NETCOREDBG_DEBUGGER_ENABLED,
                netcoredbg_exe: helper.clone(),
                expected_netcoredbg_sha256: helper_sha.clone(),
                dotnet_exe: PathBuf::from(EXPECTED_DOTNET_EXE),
                dap_command_timeout_ms: 2_000,
            };
            assert!(
                debug_external_start_inner(
                    &studio,
                    DebugExternalStartInput {
                        project_id: proj_id.clone(),
                        session_id: "dbg_disabled".into(),
                        adapter: "netcoredbg".into(),
                        artifact_path: "bin/App.dll".into(),
                        operator_confirmed: true,
                    },
                    &disabled_policy,
                )
                .await
                .is_err()
            );

            // 2. Enabled policy still denies restricted workspace, missing grant, debugpy,
            //    unconfirmed, path traversal, and tampered SHA-256 with 0 spawns.
            let enabled_policy = DebugRuntimePolicy {
                enabled: true,
                netcoredbg_exe: helper.clone(),
                expected_netcoredbg_sha256: helper_sha.clone(),
                dotnet_exe: PathBuf::from(EXPECTED_DOTNET_EXE),
                dap_command_timeout_ms: 2_000,
            };
            assert!(
                debug_external_start_inner(
                    &studio,
                    DebugExternalStartInput {
                        project_id: proj_id.clone(),
                        session_id: "dbg_restricted".into(),
                        adapter: "netcoredbg".into(),
                        artifact_path: "bin/App.dll".into(),
                        operator_confirmed: true,
                    },
                    &enabled_policy,
                )
                .await
                .is_err()
            );

            studio
                .store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();
            assert!(
                debug_external_start_inner(
                    &studio,
                    DebugExternalStartInput {
                        project_id: proj_id.clone(),
                        session_id: "dbg_no_grant".into(),
                        adapter: "netcoredbg".into(),
                        artifact_path: "bin/App.dll".into(),
                        operator_confirmed: true,
                    },
                    &enabled_policy,
                )
                .await
                .is_err()
            );

            let future = SystemTime::now() + Duration::from_secs(600);
            studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::DebugExternal, future)
                .await
                .unwrap();

            assert!(
                debug_external_start_inner(
                    &studio,
                    DebugExternalStartInput {
                        project_id: proj_id.clone(),
                        session_id: "dbg_py".into(),
                        adapter: "debugpy".into(),
                        artifact_path: "bin/App.dll".into(),
                        operator_confirmed: true,
                    },
                    &enabled_policy,
                )
                .await
                .is_err()
            );
            assert!(
                debug_external_start_inner(
                    &studio,
                    DebugExternalStartInput {
                        project_id: proj_id.clone(),
                        session_id: "dbg_unconf".into(),
                        adapter: "netcoredbg".into(),
                        artifact_path: "bin/App.dll".into(),
                        operator_confirmed: false,
                    },
                    &enabled_policy,
                )
                .await
                .is_err()
            );
            assert!(
                debug_external_start_inner(
                    &studio,
                    DebugExternalStartInput {
                        project_id: proj_id.clone(),
                        session_id: "dbg_trav".into(),
                        adapter: "netcoredbg".into(),
                        artifact_path: "../outside.dll".into(),
                        operator_confirmed: true,
                    },
                    &enabled_policy,
                )
                .await
                .is_err()
            );
            assert!(
                debug_external_start_inner(
                    &studio,
                    DebugExternalStartInput {
                        project_id: proj_id.clone(),
                        session_id: "dbg_bad_id/..".into(),
                        adapter: "netcoredbg".into(),
                        artifact_path: "bin/App.dll".into(),
                        operator_confirmed: true,
                    },
                    &enabled_policy,
                )
                .await
                .is_err()
            );
            assert!(
                debug_external_start_inner(
                    &studio,
                    DebugExternalStartInput {
                        project_id: proj_id.clone(),
                        session_id: "dbg_hardlink".into(),
                        adapter: "netcoredbg".into(),
                        artifact_path: "bin/LinkedApp.dll".into(),
                        operator_confirmed: true,
                    },
                    &enabled_policy,
                )
                .await
                .is_err(),
                "hard-linked .dll artifact must be refused"
            );

            let linked_exe_policy = DebugRuntimePolicy {
                enabled: true,
                netcoredbg_exe: helper_linked,
                expected_netcoredbg_sha256: helper_sha.clone(),
                dotnet_exe: PathBuf::from(EXPECTED_DOTNET_EXE),
                dap_command_timeout_ms: 2_000,
            };
            assert!(
                debug_external_start_inner(
                    &studio,
                    DebugExternalStartInput {
                        project_id: proj_id.clone(),
                        session_id: "dbg_linked_exe".into(),
                        adapter: "netcoredbg".into(),
                        artifact_path: "bin/App.dll".into(),
                        operator_confirmed: true,
                    },
                    &linked_exe_policy,
                )
                .await
                .is_err(),
                "hard-linked adapter executable must be refused"
            );

            let tampered_policy = DebugRuntimePolicy {
                enabled: true,
                netcoredbg_exe: helper,
                expected_netcoredbg_sha256: "0".repeat(64),
                dotnet_exe: PathBuf::from(EXPECTED_DOTNET_EXE),
                dap_command_timeout_ms: 2_000,
            };
            assert!(
                debug_external_start_inner(
                    &studio,
                    DebugExternalStartInput {
                        project_id: proj_id.clone(),
                        session_id: "dbg_tampered".into(),
                        adapter: "netcoredbg".into(),
                        artifact_path: "bin/App.dll".into(),
                        operator_confirmed: true,
                    },
                    &tampered_policy,
                )
                .await
                .is_err()
            );

            assert_eq!(
                DEBUG_STATE
                    .lock()
                    .await
                    .spawn_attempts
                    .load(Ordering::Acquire),
                before_spawns,
                "all denials must happen before any spawn"
            );
        });
    }

    #[test]
    fn f2_contained_dap_lifecycle_generation_ownership_and_timeout_recovery() {
        run_disposable_test(|res| async move {
            let _guard = exclusive_debug_state().await;
            let (studio, dir, proj_id) = disposable_studio("f2_lifecycle").await;
            res.own_dir(dir.clone());
            res.own_pool(studio.store.pool_handle());

            studio
                .store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();
            let future = SystemTime::now() + Duration::from_secs(600);
            let grant_id = studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::DebugExternal, future)
                .await
                .unwrap();

            let proj_root = {
                let svcs = studio.workbench_services.lock().await;
                svcs.get(&proj_id).unwrap().workspace_root().to_path_buf()
            };
            write_dummy_dll(&proj_root, "bin/App.dll");
            let orig_dll = write_dummy_dll(&proj_root, "bin/Orig.dll");
            let linked_dll = proj_root.join("bin/LinkedApp.dll");
            std::fs::hard_link(&orig_dll, &linked_dll).unwrap();
            std::fs::write(proj_root.join("Program.cs"), "Console.WriteLine(1);\n").unwrap();

            let helper = copy_unlinked_dap_probe_helper(&dir);
            let helper_sha = sha256_hex_file(&helper).unwrap();
            let policy = DebugRuntimePolicy {
                enabled: true,
                netcoredbg_exe: helper,
                expected_netcoredbg_sha256: helper_sha,
                dotnet_exe: PathBuf::from(EXPECTED_DOTNET_EXE),
                dap_command_timeout_ms: 400,
            };

            // 1. Clean contained DAP session lifecycle + generation & reference ownership
            let start = debug_external_start_inner(
                &studio,
                DebugExternalStartInput {
                    project_id: proj_id.clone(),
                    session_id: "dbg_ok_1".into(),
                    adapter: "netcoredbg".into(),
                    artifact_path: "bin/App.dll".into(),
                    operator_confirmed: true,
                },
                &policy,
            )
            .await
            .unwrap();
            assert_eq!(start.lifecycle, "starting");
            assert_eq!(start.generation, 1);

            let init_out = debug_external_command_inner(
                &studio,
                DebugExternalCommandInput {
                    session_id: "dbg_ok_1".into(),
                    generation: 1,
                    action: "initialize".into(),
                    thread_id: None,
                    frame_id: None,
                    variables_reference: None,
                    source_path: None,
                    lines: None,
                },
                &policy,
            )
            .await
            .unwrap();
            assert!(init_out.dap_body.is_some());

            let launch_out = debug_external_command_inner(
                &studio,
                DebugExternalCommandInput {
                    session_id: "dbg_ok_1".into(),
                    generation: 1,
                    action: "launch".into(),
                    thread_id: None,
                    frame_id: None,
                    variables_reference: None,
                    source_path: None,
                    lines: None,
                },
                &policy,
            )
            .await
            .unwrap();
            let launched = &launch_out.dap_body.unwrap()["launched"];
            assert_eq!(launched["program"], EXPECTED_DOTNET_EXE);
            assert!(launched["args"][0].as_str().unwrap().ends_with("App.dll"));

            // Traversal in setBreakpoints source_path refused
            assert!(
                debug_external_command_inner(
                    &studio,
                    DebugExternalCommandInput {
                        session_id: "dbg_ok_1".into(),
                        generation: 1,
                        action: "setBreakpoints".into(),
                        thread_id: None,
                        frame_id: None,
                        variables_reference: None,
                        source_path: Some("../secret.cs".into()),
                        lines: Some(vec![1]),
                    },
                    &policy,
                )
                .await
                .is_err()
            );

            // stackTrace -> scopes -> variables -> unowned frameId refused
            debug_external_command_inner(
                &studio,
                DebugExternalCommandInput {
                    session_id: "dbg_ok_1".into(),
                    generation: 1,
                    action: "stackTrace".into(),
                    thread_id: Some(1),
                    frame_id: None,
                    variables_reference: None,
                    source_path: None,
                    lines: None,
                },
                &policy,
            )
            .await
            .unwrap();
            assert!(
                debug_external_command_inner(
                    &studio,
                    DebugExternalCommandInput {
                        session_id: "dbg_ok_1".into(),
                        generation: 1,
                        action: "scopes".into(),
                        thread_id: None,
                        frame_id: Some(999_999),
                        variables_reference: None,
                        source_path: None,
                        lines: None,
                    },
                    &policy,
                )
                .await
                .is_err()
            );
            debug_external_command_inner(
                &studio,
                DebugExternalCommandInput {
                    session_id: "dbg_ok_1".into(),
                    generation: 1,
                    action: "scopes".into(),
                    thread_id: None,
                    frame_id: Some(101),
                    variables_reference: None,
                    source_path: None,
                    lines: None,
                },
                &policy,
            )
            .await
            .unwrap();
            debug_external_command_inner(
                &studio,
                DebugExternalCommandInput {
                    session_id: "dbg_ok_1".into(),
                    generation: 1,
                    action: "variables".into(),
                    thread_id: None,
                    frame_id: None,
                    variables_reference: Some(202),
                    source_path: None,
                    lines: None,
                },
                &policy,
            )
            .await
            .unwrap();

            // Step advances generation and invalidates old frame/var refs
            let next_out = debug_external_command_inner(
                &studio,
                DebugExternalCommandInput {
                    session_id: "dbg_ok_1".into(),
                    generation: 1,
                    action: "next".into(),
                    thread_id: Some(1),
                    frame_id: None,
                    variables_reference: None,
                    source_path: None,
                    lines: None,
                },
                &policy,
            )
            .await
            .unwrap();
            assert_eq!(next_out.generation, 2);

            let disc = debug_external_command_inner(
                &studio,
                DebugExternalCommandInput {
                    session_id: "dbg_ok_1".into(),
                    generation: 2,
                    action: "disconnect".into(),
                    thread_id: None,
                    frame_id: None,
                    variables_reference: None,
                    source_path: None,
                    lines: None,
                },
                &policy,
            )
            .await
            .unwrap();
            assert_eq!(disc.lifecycle, "terminated");
            let row = studio
                .store
                .get_external_debug_session("dbg_ok_1")
                .await
                .unwrap()
                .unwrap();
            assert_eq!(row.lifecycle, "terminated");
            assert!(!row.recovery_required);

            // 2. Bounded DAP timeout kills hung worker + descendant, marks unknown + recovery_required,
            //    blocks new starts, and clears only via verified Job Object quiescence evidence.
            debug_external_start_inner(
                &studio,
                DebugExternalStartInput {
                    project_id: proj_id.clone(),
                    session_id: "dbg_hang_1".into(),
                    adapter: "netcoredbg".into(),
                    artifact_path: "bin/App.dll".into(),
                    operator_confirmed: true,
                },
                &policy,
            )
            .await
            .unwrap();
            let timeout_err = debug_external_command_inner(
                &studio,
                DebugExternalCommandInput {
                    session_id: "dbg_hang_1".into(),
                    generation: 1,
                    action: "next".into(),
                    thread_id: Some(999),
                    frame_id: None,
                    variables_reference: None,
                    source_path: None,
                    lines: None,
                },
                &policy,
            )
            .await
            .unwrap_err();
            assert!(timeout_err.contains("timed out"));

            let hang_row = studio
                .store
                .get_external_debug_session("dbg_hang_1")
                .await
                .unwrap()
                .unwrap();
            assert_eq!(hang_row.lifecycle, "unknown");
            assert!(hang_row.recovery_required);

            // New debug start blocked while recovery_required = true
            let blocked_err = debug_external_start_inner(
                &studio,
                DebugExternalStartInput {
                    project_id: proj_id.clone(),
                    session_id: "dbg_blocked".into(),
                    adapter: "netcoredbg".into(),
                    artifact_path: "bin/App.dll".into(),
                    operator_confirmed: true,
                },
                &policy,
            )
            .await
            .unwrap_err();
            assert!(blocked_err.contains("recovery"));

            // Operator confirmation clears recovery using backend Job Object quiescence witness
            resolve_external_debug_recovery_inner(&studio, &proj_id, "dbg_hang_1", true)
                .await
                .unwrap();
            let resolved_row = studio
                .store
                .get_external_debug_session("dbg_hang_1")
                .await
                .unwrap()
                .unwrap();
            assert_eq!(resolved_row.lifecycle, "unknown");
            assert!(!resolved_row.recovery_required);

            // 3. Startup reconciliation marks interrupted 'running' debug session unknown + recovery_required,
            //    and fails closed without an in-process Job Object witness.
            sqlx::query(
                "INSERT INTO external_debug_sessions(session_id, actor, workspace_id, project_id, grant_id, adapter, adapter_sha256, artifact_path, artifact_sha256, source_revision, generation, lifecycle, recovery_required, created_at, updated_at)
                 VALUES ('dbg_crash_1', ?, ?, ?, ?, 'netcoredbg', ?, 'bin/App.dll', 'abc', 'abc', 1, 'running', 0, 1000, 1000)",
            )
            .bind(BROKER_ACTOR)
            .bind(WORKSPACE)
            .bind(&proj_id)
            .bind(grant_id)
            .bind("a".repeat(64))
            .execute(studio.store.pool_handle())
            .await
            .unwrap();
            let reconciled = studio
                .store
                .reconcile_interrupted_runs_on_startup(now_ms())
                .await
                .unwrap();
            assert_eq!(reconciled, 1);
            let crashed_row = studio
                .store
                .get_external_debug_session("dbg_crash_1")
                .await
                .unwrap()
                .unwrap();
            assert_eq!(crashed_row.lifecycle, "unknown");
            assert!(crashed_row.recovery_required);
            assert!(
                resolve_external_debug_recovery_inner(&studio, &proj_id, "dbg_crash_1", true)
                    .await
                    .is_err(),
                "cross-restart debug session without quiescence witness must fail closed"
            );
        });
    }

    #[test]
    fn f2_max_sessions_and_non_blocking_concurrent_dap_sessions() {
        run_disposable_test(|res| async move {
            let _guard = exclusive_debug_state().await;
            let (studio, dir, proj_id) = disposable_studio("f2_conc").await;
            res.own_dir(dir.clone());
            res.own_pool(studio.store.pool_handle());

            studio
                .store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();
            let future = SystemTime::now() + Duration::from_secs(600);
            studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::DebugExternal, future)
                .await
                .unwrap();

            let proj_root = {
                let svcs = studio.workbench_services.lock().await;
                svcs.get(&proj_id).unwrap().workspace_root().to_path_buf()
            };
            write_dummy_dll(&proj_root, "bin/App.dll");
            let helper = copy_unlinked_dap_probe_helper(&dir);
            let helper_sha = sha256_hex_file(&helper).unwrap();
            let policy = DebugRuntimePolicy {
                enabled: true,
                netcoredbg_exe: helper,
                expected_netcoredbg_sha256: helper_sha,
                dotnet_exe: PathBuf::from(EXPECTED_DOTNET_EXE),
                dap_command_timeout_ms: 800,
            };

            for sid in ["dbg_c1", "dbg_c2"] {
                debug_external_start_inner(
                    &studio,
                    DebugExternalStartInput {
                        project_id: proj_id.clone(),
                        session_id: sid.into(),
                        adapter: "netcoredbg".into(),
                        artifact_path: "bin/App.dll".into(),
                        operator_confirmed: true,
                    },
                    &policy,
                )
                .await
                .unwrap();
            }

            // 3rd concurrent session must be refused cleanly.
            let cap_err = debug_external_start_inner(
                &studio,
                DebugExternalStartInput {
                    project_id: proj_id.clone(),
                    session_id: "dbg_c3".into(),
                    adapter: "netcoredbg".into(),
                    artifact_path: "bin/App.dll".into(),
                    operator_confirmed: true,
                },
                &policy,
            )
            .await
            .unwrap_err();
            assert!(cap_err.contains("Maximum concurrent"));

            // Session 2 must NOT block on Session 1's stalled DAP command (DEBUG_STATE lock not held across I/O).
            let (s1_res, s2_res) = tokio::join!(
                debug_external_command_inner(
                    &studio,
                    DebugExternalCommandInput {
                        session_id: "dbg_c1".into(),
                        generation: 1,
                        action: "next".into(),
                        thread_id: Some(999),
                        frame_id: None,
                        variables_reference: None,
                        source_path: None,
                        lines: None,
                    },
                    &policy,
                ),
                debug_external_command_inner(
                    &studio,
                    DebugExternalCommandInput {
                        session_id: "dbg_c2".into(),
                        generation: 1,
                        action: "initialize".into(),
                        thread_id: None,
                        frame_id: None,
                        variables_reference: None,
                        source_path: None,
                        lines: None,
                    },
                    &policy,
                )
            );
            assert!(s1_res.is_err());
            assert!(s2_res.is_ok());

            let disc2 = debug_external_command_inner(
                &studio,
                DebugExternalCommandInput {
                    session_id: "dbg_c2".into(),
                    generation: 1,
                    action: "disconnect".into(),
                    thread_id: None,
                    frame_id: None,
                    variables_reference: None,
                    source_path: None,
                    lines: None,
                },
                &policy,
            )
            .await
            .unwrap();
            assert_eq!(disc2.lifecycle, "terminated");
        });
    }

    #[test]
    fn f2_durable_witness_evidence_resolves_recovery_across_restart() {
        run_disposable_test(|res| async move {
            let _guard = exclusive_debug_state().await;
            let (studio, dir, proj_id) = disposable_studio("f2_durable").await;
            res.own_dir(dir.clone());
            res.own_pool(studio.store.pool_handle());

            studio
                .store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();
            let future = SystemTime::now() + Duration::from_secs(600);
            studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::DebugExternal, future)
                .await
                .unwrap();

            let proj_root = {
                let svcs = studio.workbench_services.lock().await;
                svcs.get(&proj_id).unwrap().workspace_root().to_path_buf()
            };
            write_dummy_dll(&proj_root, "bin/App.dll");
            let helper = copy_unlinked_dap_probe_helper(&dir);
            let helper_sha = sha256_hex_file(&helper).unwrap();
            let policy = DebugRuntimePolicy {
                enabled: true,
                netcoredbg_exe: helper,
                expected_netcoredbg_sha256: helper_sha,
                dotnet_exe: PathBuf::from(EXPECTED_DOTNET_EXE),
                dap_command_timeout_ms: 400,
            };

            debug_external_start_inner(
                &studio,
                DebugExternalStartInput {
                    project_id: proj_id.clone(),
                    session_id: "dbg_dur_1".into(),
                    adapter: "netcoredbg".into(),
                    artifact_path: "bin/App.dll".into(),
                    operator_confirmed: true,
                },
                &policy,
            )
            .await
            .unwrap();

            // Trigger the bounded DAP timeout; finalization must durably persist the
            // process witness and the live Job Object quiescence evidence.
            let timeout_err = debug_external_command_inner(
                &studio,
                DebugExternalCommandInput {
                    session_id: "dbg_dur_1".into(),
                    generation: 1,
                    action: "next".into(),
                    thread_id: Some(999),
                    frame_id: None,
                    variables_reference: None,
                    source_path: None,
                    lines: None,
                },
                &policy,
            )
            .await
            .unwrap_err();
            assert!(timeout_err.contains("timed out"));

            let witnesses = studio
                .store
                .list_debug_process_witnesses("dbg_dur_1")
                .await
                .unwrap();
            assert_eq!(witnesses.len(), 1, "exactly one dispatch witness expected");
            let witness = &witnesses[0];
            assert!(witness.quiescence_proven);
            assert_eq!(witness.remaining_active_processes, Some(0));
            assert!(witness.exited_at.is_some());
            assert!(witness.root_pid > 0 && witness.creation_time_100ns > 0);
            assert!(witness.watchdog_pid > 0 && witness.watchdog_creation_time_100ns > 0);

            let quiescence = studio
                .store
                .list_debug_watchdog_quiescence("dbg_dur_1")
                .await
                .unwrap();
            assert_eq!(quiescence.len(), 1, "live quiescence evidence expected");
            assert_eq!(quiescence[0].evidence_source, "live_job_object");
            assert!(quiescence[0].quiescence_proven);
            assert_eq!(quiescence[0].active_processes, 0);
            assert_eq!(quiescence[0].worker_pid, witness.root_pid);
            assert_eq!(
                quiescence[0].worker_creation_time_100ns,
                witness.creation_time_100ns
            );
            assert_eq!(quiescence[0].evidence_digest.len(), 64);

            // Wait for the watchdog companion to exit so OS-exit verification in the
            // durable resolution path is deterministic (it may shut down asynchronously
            // when the DAP worker was not recovered from the bounded exchange).
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                match verify_process_identity_exited(
                    quiescence[0].watchdog_pid,
                    quiescence[0].watchdog_creation_time_100ns,
                ) {
                    Ok(ProcessExitVerification::Exited { .. })
                    | Ok(ProcessExitVerification::NotFound) => break,
                    _ if std::time::Instant::now() >= deadline => {
                        panic!("watchdog companion did not exit before durable resolution")
                    }
                    _ => tokio::time::sleep(Duration::from_millis(50)).await,
                }
            }

            // Simulate a Studio restart: in-memory quiescence witness state is gone.
            DEBUG_STATE.lock().await.proven_quiescent_sessions.clear();

            // The durable watchdog-quiescence evidence must resolve recovery cross-restart.
            resolve_external_debug_recovery_inner(&studio, &proj_id, "dbg_dur_1", true)
                .await
                .unwrap();
            let resolution = studio
                .store
                .get_debug_recovery_resolution("dbg_dur_1")
                .await
                .unwrap()
                .expect("durable resolution must be recorded");
            assert_eq!(
                resolution.containment_mechanism,
                "windows_job_object_watchdog"
            );
            assert_eq!(resolution.evidence_kind, "job_object_quiescence_witness");
            let row = studio
                .store
                .get_external_debug_session("dbg_dur_1")
                .await
                .unwrap()
                .unwrap();
            assert!(!row.recovery_required);
        });
    }
}
