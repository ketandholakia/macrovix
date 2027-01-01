//! Stage A mock-only execution, debug, and batch command handlers (T5-09 Stage A).
//!
//! Exact 6-command increment (`33 -> 39`, `main` window only):
//! * `execution_run`
//! * `execution_cancel`
//! * `execution_status`
//! * `debug_session_start`
//! * `debug_session_step`
//! * `batch_run`
//!
//! `gms_inspect`, external runtime workers (`dotnet`/`python`/`javascript`),
//! and native CorelDRAW execution remain inactive and are refused before dispatch.

use crate::{BROKER_ACTOR, Studio, WORKSPACE};
use macrovix_database::execution::{
    BatchItemPersistence, ExternalBatchItemInit, ExternalBatchItemUpdate, NewExecutionRun,
    NewRuntimeConsent, RecoveryWitnessToken, RuntimeConsentConsumeRequest,
    VerifiedBatchRecoveryEvidence, now_unix_ms,
};
use macrovix_database::sqlx;
use macrovix_execution_manager::ExecutionManager;
use macrovix_execution_manager::batch::run_mock_batch;
use macrovix_execution_manager::csharp_build::validate_build_identifier;
use macrovix_execution_manager::external_batch::MAX_EXTERNAL_BATCH_CONCURRENCY;
use macrovix_execution_manager::external_worker::{
    ContainedWorker, EXPECTED_DOTNET_EXE, EXPECTED_DOTNET_SHA256, EXPECTED_NODE_EXE,
    EXPECTED_NODE_SHA256, ProcessExitVerification, WorkerTerminationWitness, sha256_hex_bytes,
    sha256_hex_file, verify_process_identity_exited,
};
use macrovix_execution_manager::limits::{BoundedLogBuffer, MAX_BATCH_ITEMS};
use macrovix_execution_manager::mock_dap::MockDebugAdapter;
use macrovix_execution_manager::runtime_consent::{
    EXPECTED_PYTHON_313_16_SHA256, PYTHON_WORKSPACE_EXECUTION_ENABLED, StagedArtifact,
    StagedPrebuiltDotnet, StagedWorkspacePython, StagedWorkspaceScript,
    analyze_mjs_dependency_closure, analyze_prebuilt_dotnet_closure, analyze_py_dependency_closure,
    normalize_workspace_rel_source_path,
};
use macrovix_execution_manager::state::ExecutionAuthContext;
use macrovix_platform_core::WorkspaceTrust;
use macrovix_protocol::execution::{
    BatchRunRequest, BatchRunResult, BreakpointSpec, DebugSessionStartRequest, DebugSessionStatus,
    DebugStepRequest, ExecutionCancelRequest, ExecutionCancelResult, ExecutionRequest,
    ExecutionResult, LogLine,
};
use macrovix_security::Scope;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};
use tauri::State;

const MAX_ISSUED_PREVIEWS: usize = 512;

#[derive(Debug)]
pub struct ExecutionHostState {
    pub manager: ExecutionManager,
    pub dap: MockDebugAdapter,
    pub cancel_tokens: BTreeMap<String, Arc<AtomicBool>>,
    pub generation_counter: i64,
    pub issued_previews: BTreeMap<String, AuthoritativeExecutionPreview>,
    pub external_worker_spawn_attempts: Arc<AtomicUsize>,
    /// Global concurrency gate shared across standalone external runtime runs and
    /// Stage F3 mixed-runtime batches (strictly capped at `MAX_EXTERNAL_BATCH_CONCURRENCY`).
    pub external_runtime_semaphore: Arc<tokio::sync::Semaphore>,
}

impl Default for ExecutionHostState {
    fn default() -> Self {
        Self {
            manager: ExecutionManager::default(),
            dap: MockDebugAdapter::default(),
            cancel_tokens: BTreeMap::new(),
            generation_counter: 0,
            issued_previews: BTreeMap::new(),
            external_worker_spawn_attempts: Arc::new(AtomicUsize::new(0)),
            external_runtime_semaphore: Arc::new(tokio::sync::Semaphore::new(
                MAX_EXTERNAL_BATCH_CONCURRENCY,
            )),
        }
    }
}

async fn acquire_external_runtime_permit(
    studio: &Studio,
) -> Result<tokio::sync::OwnedSemaphorePermit, &'static str> {
    let semaphore = Arc::clone(
        &studio
            .execution_state
            .lock()
            .await
            .external_runtime_semaphore,
    );
    semaphore
        .acquire_owned()
        .await
        .map_err(|_| "External runtime concurrency limiter unavailable.")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuthoritativeExecutionPreview {
    pub preview_id: String,
    pub preview_digest: String,
    pub actor: String,
    pub workspace_id: String,
    pub project_id: String,
    pub execution_id: String,
    pub runtime: String,
    pub execution_mode: String,
    pub executable_path: String,
    pub executable_sha256: String,
    pub artifact_path: String,
    pub artifact_sha256: String,
    pub source_revision: String,
    pub dependency_manifest_sha256: String,
    pub dependency_paths: Vec<String>,
    pub canonical_arguments: String,
    pub execution_context_id: String,
    pub working_directory: String,
    pub timeout_ms: u32,
    pub issued_at_epoch_ms: i64,
    pub consent_expires_at_epoch_ms: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageAExecutionRunInput {
    #[serde(flatten)]
    pub request: ExecutionRequest,
    pub operator_confirmed: bool,
    #[serde(default)]
    pub consent_id: Option<String>,
    #[serde(default)]
    pub approved_preview_id: Option<String>,
    #[serde(default)]
    pub approved_preview_digest: Option<String>,
    #[serde(default)]
    pub approved_preview_expires_at_epoch_ms: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageADebugStepInput {
    #[serde(flatten)]
    pub step: DebugStepRequest,
    pub project_id: String,
    #[serde(default)]
    pub breakpoints: Option<Vec<BreakpointSpec>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageABatchRunInput {
    #[serde(flatten)]
    pub request: BatchRunRequest,
    #[serde(default)]
    pub existing_outputs: Vec<String>,
    pub operator_confirmed: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageAExecutionStatusInput {
    pub project_id: String,
    #[serde(default)]
    pub preview_request: Option<ExecutionRequest>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StageAExecutionStatusSnapshot {
    pub project_id: String,
    pub active_runs: usize,
    pub recovery_blocked: bool,
    pub unresolved_recovery_ids: Vec<String>,
    pub recent_runs: Vec<StageARunSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<AuthoritativeExecutionPreview>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StageARunSummary {
    pub execution_id: String,
    pub runtime: String,
    pub lifecycle: String,
    pub rpc_outcome: String,
    pub recovery_required: bool,
    pub error_code: String,
    pub log_line_count: i64,
    pub log_truncated: bool,
}

async fn authorize_mock_execution(
    studio: &Studio,
    project_id: &str,
    session_id: &str,
    operator_confirmed: bool,
) -> Result<(i64, ExecutionAuthContext), &'static str> {
    if project_id.trim().is_empty() || project_id.len() > 64 {
        return Err("Invalid project identifier.");
    }
    if !studio
        .workbench_services
        .lock()
        .await
        .contains_key(project_id)
    {
        return Err("Project is not registered in the current workspace.");
    }
    let known = studio
        .store
        .workspace_known(WORKSPACE)
        .await
        .map_err(|_| "Workspace state is unavailable.")?;
    if !known {
        return Err("Workspace is not registered.");
    }
    let trust = studio
        .store
        .trust(WORKSPACE)
        .await
        .map_err(|_| "Workspace state is unavailable.")?;
    if trust != WorkspaceTrust::Trusted {
        return Err("Restricted workspaces cannot run production execution commands.");
    }
    let now = SystemTime::now();
    let Some((grant_id, _grant)) = studio
        .store
        .active_grant_with_id(BROKER_ACTOR, WORKSPACE, Scope::ExecuteMock, now)
        .await
        .map_err(|_| "Execution authorization is unavailable.")?
    else {
        return Err("A live, unexpired execute_mock grant is required.");
    };

    Ok((
        grant_id,
        ExecutionAuthContext {
            workspace_id: WORKSPACE.to_string(),
            workspace_trusted: true,
            actor: BROKER_ACTOR.to_string(),
            execution_grant_active: true,
            grant_expired: false,
            grant_revoked: false,
            session_id: session_id.to_string(),
            session_current: !session_id.trim().is_empty(),
            operator_confirmed,
        },
    ))
}

const EXPECTED_DOTNET_WORKER_SHA256: &str =
    "8880F240E4ED63A6DBFD00323ED33DD0026FDD5E1EE0A1AC45D96C8411575965";
const EXPECTED_NODE_WORKER_SHA256: &str =
    "03CADCEE7218CFEA39BD3A9FA19C056E24D861E17BBB56266DEBB773456284B0";

pub(crate) fn protocol_runtime_to_db(protocol_rt: &str) -> Result<&'static str, &'static str> {
    match protocol_rt {
        "mock" => Ok("mock"),
        "dotnet" => Ok("dotnet"),
        "javascript" => Ok("nodejs"),
        "python" => {
            if PYTHON_WORKSPACE_EXECUTION_ENABLED {
                Ok("python")
            } else {
                Err("Python runtime execution is disabled.")
            }
        }
        "vba" | "native" => Err("Native CorelDRAW / VBA execution is blocked."),
        _ => Err("Unsupported runtime identifier."),
    }
}

fn installed_python_exe() -> Result<PathBuf, &'static str> {
    let local_app_data =
        std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA environment variable missing.")?;
    let p = PathBuf::from(local_app_data)
        .join("MacroVix")
        .join("tools")
        .join("python-3.13.16-x64")
        .join("python.exe");
    if !p.is_file() {
        return Err("Qualified Python 3.13.16 x64 executable is not installed.");
    }
    Ok(p)
}

fn repo_root_for_allowlisted_workers() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .expect("repo root")
        .to_path_buf()
}

fn resolve_allowlisted_worker(
    db_runtime: &str,
) -> Result<
    (
        &'static str,
        &'static str,
        PathBuf,
        &'static str,
        Vec<PathBuf>,
    ),
    &'static str,
> {
    let root = repo_root_for_allowlisted_workers();
    match db_runtime {
        "dotnet" => {
            let dll = root.join(
                r"native\src\MacroVix.SyntheticWorker\bin\Debug\net10.0\MacroVix.SyntheticWorker.dll",
            );
            let rc = root.join(
                r"native\src\MacroVix.SyntheticWorker\bin\Debug\net10.0\MacroVix.SyntheticWorker.runtimeconfig.json",
            );
            let deps = root.join(
                r"native\src\MacroVix.SyntheticWorker\bin\Debug\net10.0\MacroVix.SyntheticWorker.deps.json",
            );
            Ok((
                EXPECTED_DOTNET_EXE,
                EXPECTED_DOTNET_SHA256,
                dll,
                EXPECTED_DOTNET_WORKER_SHA256,
                vec![rc, deps],
            ))
        }
        "nodejs" => {
            let script = root.join(r"tools\workers\synthetic-node-worker.mjs");
            Ok((
                EXPECTED_NODE_EXE,
                EXPECTED_NODE_SHA256,
                script,
                EXPECTED_NODE_WORKER_SHA256,
                Vec::new(),
            ))
        }
        _ => Err("Runtime is not allowlisted for Stage B external execution."),
    }
}

fn validate_allowlisted_action(entry_point: &str) -> Result<&'static str, &'static str> {
    match entry_point {
        "identify" => Ok("identify"),
        "execute" => Ok("execute"),
        "fail" => Ok("fail"),
        "sleep" => Ok("sleep"),
        "spawnDescendant" => Ok("spawnDescendant"),
        _ => Err("Arbitrary scripts or unallowlisted entry points are refused in Stage B."),
    }
}

pub(crate) async fn execution_run_inner(
    studio: &Studio,
    input: StageAExecutionRunInput,
) -> Result<ExecutionResult, &'static str> {
    let db_runtime = protocol_runtime_to_db(&input.request.runtime)?;
    if db_runtime != "mock" {
        return execution_run_external_stage_b(studio, input, db_runtime).await;
    }
    let (grant_id, auth) = authorize_mock_execution(
        studio,
        &input.request.project_id,
        &input.request.session_id,
        input.operator_confirmed,
    )
    .await?;

    let unresolved = studio
        .store
        .unresolved_recovery_runs(WORKSPACE)
        .await
        .map_err(|_| "Recovery state unavailable.")?;
    if !unresolved.is_empty() {
        return Err("Execution blocked until unresolved UNKNOWN outcome is reconciled.");
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let created_at = now_unix_ms();
    let generation = {
        let mut state = studio.execution_state.lock().await;
        state.generation_counter += 1;
        state
            .cancel_tokens
            .insert(input.request.execution_id.clone(), Arc::clone(&cancel));
        state.generation_counter
    };

    studio
        .store
        .create_execution_run(&NewExecutionRun {
            execution_id: &input.request.execution_id,
            workspace_id: WORKSPACE,
            project_id: &input.request.project_id,
            actor: BROKER_ACTOR,
            runtime: "mock",
            session_id: &input.request.session_id,
            generation,
            grant_id,
            grant_scope: "execute_mock",
            context_id: &input.request.permission_profile_id,
            created_at,
        })
        .await
        .map_err(|_| "Duplicate or invalid execution record rejected.")?;

    if input.operator_confirmed && !cancel.load(Ordering::Acquire) {
        studio
            .store
            .record_dispatch_intent(&input.request.execution_id, generation, now_unix_ms())
            .await
            .map_err(|_| "Could not persist durable dispatch intent.")?;
    }

    let result = {
        let mut state = studio.execution_state.lock().await;
        let outcome = state.manager.run_mock(&input.request, &auth, &cancel);
        state.cancel_tokens.remove(&input.request.execution_id);
        outcome?
    };

    let raw_logs: Vec<String> = result.logs.iter().map(|l| l.text.clone()).collect();
    studio
        .store
        .finalize_execution_run_with_logs(
            &result.execution_id,
            WORKSPACE,
            BROKER_ACTOR,
            generation,
            &result.lifecycle,
            &result.rpc_outcome,
            result.recovery_required,
            &result.rpc_outcome,
            &result.error_code,
            &result.error_message,
            &raw_logs,
            now_unix_ms(),
        )
        .await
        .map_err(|_| "Could not persist execution outcome.")?;

    Ok(result)
}

fn compute_dependency_manifest_sha256(dep_paths: &[PathBuf]) -> Result<String, &'static str> {
    let mut mat = String::new();
    for dep in dep_paths {
        let sha = sha256_hex_file(dep).map_err(|_| "Dependency verification failed.")?;
        if let Some(name) = dep.file_name().and_then(|n| n.to_str()) {
            mat.push_str(&format!("{name}={sha}\n"));
        }
    }
    Ok(sha256_hex_bytes(mat.as_bytes()))
}

fn generate_unpredictable_preview_id() -> Result<String, &'static str> {
    let mut buf = [0u8; 32];
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        unsafe extern "system" {
            fn BCryptGenRandom(
                hAlgorithm: *mut std::ffi::c_void,
                pbBuffer: *mut u8,
                cbBuffer: u32,
                dwFlags: u32,
            ) -> i32;
        }
        const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status != 0 {
            return Err("Could not generate secure preview identifier.");
        }
    }
    #[cfg(not(windows))]
    {
        return Err("Secure preview identifier generation requires Windows BCryptGenRandom.");
    }
    let mut hex = String::with_capacity(5 + 64);
    hex.push_str("prev_");
    for b in buf {
        hex.push_str(&format!("{b:02x}"));
    }
    Ok(hex)
}

fn parse_workspace_script_args(raw: &str) -> Result<Vec<String>, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "{}" || trimmed == "[]" {
        return Ok(Vec::new());
    }
    let val: serde_json::Value = serde_json::from_str(trimmed)
        .map_err(|_| "Canonical arguments must be '{}', '[]', or a JSON string array.")?;
    let arr = val
        .as_array()
        .ok_or("Canonical arguments must be a JSON array of strings.")?;
    if arr.len() > 16 {
        return Err("Workspace script supports at most 16 arguments.");
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let s = item
            .as_str()
            .ok_or("Each workspace script argument must be a string.")?;
        if s.len() > 256 || s.contains('\0') {
            return Err("Workspace script argument exceeds 256 chars or contains NUL.");
        }
        out.push(s.to_string());
    }
    Ok(out)
}

fn compute_authoritative_preview_digest(preview: &AuthoritativeExecutionPreview) -> String {
    let deps_joined = preview.dependency_paths.join("|");
    let payload = format!(
        "preview_id={}\nactor={}\nworkspace={}\nproject={}\nexec_id={}\nruntime={}\nmode={}\nexe_path={}\nexe_sha={}\nart_path={}\nart_sha={}\nsrc_rev={}\ndep_sha={}\ndeps={}\nargs={}\nctx={}\ncwd={}\ntimeout_ms={}\nissued_at={}\nexpires_at={}\n",
        preview.preview_id,
        preview.actor,
        preview.workspace_id,
        preview.project_id,
        preview.execution_id,
        preview.runtime,
        preview.execution_mode,
        preview.executable_path,
        preview.executable_sha256,
        preview.artifact_path,
        preview.artifact_sha256,
        preview.source_revision,
        preview.dependency_manifest_sha256,
        deps_joined,
        preview.canonical_arguments,
        preview.execution_context_id,
        preview.working_directory,
        preview.timeout_ms,
        preview.issued_at_epoch_ms,
        preview.consent_expires_at_epoch_ms,
    );
    sha256_hex_bytes(payload.as_bytes())
}

async fn build_authoritative_execution_preview(
    studio: &Studio,
    request: &ExecutionRequest,
    db_runtime: &'static str,
    preview_id: String,
    issued_at_epoch_ms: i64,
    consent_expires_at_epoch_ms: i64,
) -> Result<AuthoritativeExecutionPreview, &'static str> {
    if request.execution_id.trim().is_empty() || request.execution_id.len() > 128 {
        return Err("Invalid execution identifier.");
    }
    if request.project_id.trim().is_empty() || request.project_id.len() > 64 {
        return Err("Invalid project identifier.");
    }
    if request.timeout_ms == 0 || request.timeout_ms > 30_000 {
        return Err("External runtime timeoutMs must be between 1 and 30000.");
    }

    let project_root = {
        let services = studio.workbench_services.lock().await;
        let svc = services
            .get(&request.project_id)
            .ok_or("Project is not registered in the current workspace.")?;
        svc.workspace_root().to_path_buf()
    };
    let known = studio
        .store
        .workspace_known(WORKSPACE)
        .await
        .map_err(|_| "Workspace state is unavailable.")?;
    if !known {
        return Err("Workspace is not registered.");
    }
    let trust = studio
        .store
        .trust(WORKSPACE)
        .await
        .map_err(|_| "Workspace state is unavailable.")?;
    if trust != WorkspaceTrust::Trusted {
        return Err("Restricted workspaces cannot run external runtime commands.");
    }

    let now_sys = SystemTime::now();
    let Some((_grant_id, _grant)) = studio
        .store
        .active_grant_with_id(BROKER_ACTOR, WORKSPACE, Scope::ExecuteRuntime, now_sys)
        .await
        .map_err(|_| "Execution authorization is unavailable.")?
    else {
        return Err("A live, unexpired execute_runtime grant is required.");
    };

    let is_synthetic = validate_allowlisted_action(&request.entry_point).is_ok();
    let mut preview = if is_synthetic {
        let (exe_str, exe_sha, artifact_path, expected_art_sha, dep_paths) =
            resolve_allowlisted_worker(db_runtime)?;
        let exe_path = PathBuf::from(exe_str);
        let actual_exe_sha =
            sha256_hex_file(&exe_path).map_err(|_| "Runtime executable verification failed.")?;
        if !actual_exe_sha.eq_ignore_ascii_case(exe_sha) {
            return Err("Runtime executable SHA-256 mismatch.");
        }
        let actual_art_sha =
            sha256_hex_file(&artifact_path).map_err(|_| "Artifact verification failed.")?;
        if !actual_art_sha.eq_ignore_ascii_case(expected_art_sha) {
            return Err("Artifact SHA-256 mismatch.");
        }
        let dependency_manifest_sha256 = compute_dependency_manifest_sha256(&dep_paths)?;
        let working_directory = std::env::temp_dir()
            .join("macrovix-stageb-staging")
            .to_string_lossy()
            .to_string();
        let artifact_path_str = artifact_path.to_string_lossy().to_string();
        AuthoritativeExecutionPreview {
            preview_id,
            preview_digest: String::new(),
            actor: BROKER_ACTOR.to_string(),
            workspace_id: WORKSPACE.to_string(),
            project_id: request.project_id.clone(),
            execution_id: request.execution_id.clone(),
            runtime: db_runtime.to_string(),
            execution_mode: "syntheticWorker".to_string(),
            executable_path: exe_str.to_string(),
            executable_sha256: actual_exe_sha,
            artifact_path: artifact_path_str,
            artifact_sha256: actual_art_sha.clone(),
            source_revision: actual_art_sha,
            dependency_manifest_sha256,
            dependency_paths: dep_paths
                .iter()
                .map(|p| p.to_string_lossy().to_string())
                .collect(),
            canonical_arguments: request.arguments_summary.clone(),
            execution_context_id: request.permission_profile_id.clone(),
            working_directory,
            timeout_ms: request.timeout_ms,
            issued_at_epoch_ms,
            consent_expires_at_epoch_ms,
        }
    } else if db_runtime == "nodejs" {
        let _args = parse_workspace_script_args(&request.arguments_summary)?;
        let exe_path = PathBuf::from(EXPECTED_NODE_EXE);
        let actual_exe_sha =
            sha256_hex_file(&exe_path).map_err(|_| "Runtime executable verification failed.")?;
        if !actual_exe_sha.eq_ignore_ascii_case(EXPECTED_NODE_SHA256) {
            return Err("Node.js executable SHA-256 mismatch.");
        }
        let closure = analyze_mjs_dependency_closure(&project_root, &request.entry_point)?;
        let working_directory = std::env::temp_dir()
            .join("macrovix-stagec-staging")
            .join(&request.execution_id)
            .to_string_lossy()
            .to_string();
        AuthoritativeExecutionPreview {
            preview_id,
            preview_digest: String::new(),
            actor: BROKER_ACTOR.to_string(),
            workspace_id: WORKSPACE.to_string(),
            project_id: request.project_id.clone(),
            execution_id: request.execution_id.clone(),
            runtime: "nodejs".to_string(),
            execution_mode: "workspaceNodeJs".to_string(),
            executable_path: EXPECTED_NODE_EXE.to_string(),
            executable_sha256: actual_exe_sha,
            artifact_path: closure.entry_rel_path,
            artifact_sha256: closure.entry_sha256,
            source_revision: closure.source_revision,
            dependency_manifest_sha256: closure.dependency_manifest_sha256,
            dependency_paths: closure.dependency_rel_paths,
            canonical_arguments: request.arguments_summary.clone(),
            execution_context_id: request.permission_profile_id.clone(),
            working_directory,
            timeout_ms: request.timeout_ms,
            issued_at_epoch_ms,
            consent_expires_at_epoch_ms,
        }
    } else if db_runtime == "dotnet" {
        let _args = parse_workspace_script_args(&request.arguments_summary)?;
        let exe_path = PathBuf::from(EXPECTED_DOTNET_EXE);
        let actual_exe_sha =
            sha256_hex_file(&exe_path).map_err(|_| "Runtime executable verification failed.")?;
        if !actual_exe_sha.eq_ignore_ascii_case(EXPECTED_DOTNET_SHA256) {
            return Err(".NET executable SHA-256 mismatch.");
        }
        let closure = analyze_prebuilt_dotnet_closure(&project_root, &request.entry_point)?;
        let working_directory = std::env::temp_dir()
            .join("macrovix-staged-dotnet")
            .join(&request.execution_id)
            .to_string_lossy()
            .to_string();
        AuthoritativeExecutionPreview {
            preview_id,
            preview_digest: String::new(),
            actor: BROKER_ACTOR.to_string(),
            workspace_id: WORKSPACE.to_string(),
            project_id: request.project_id.clone(),
            execution_id: request.execution_id.clone(),
            runtime: "dotnet".to_string(),
            execution_mode: "workspacePrebuiltDotNet".to_string(),
            executable_path: EXPECTED_DOTNET_EXE.to_string(),
            executable_sha256: actual_exe_sha,
            artifact_path: closure.entry_rel_path,
            artifact_sha256: closure.entry_sha256,
            source_revision: closure.source_revision,
            dependency_manifest_sha256: closure.dependency_manifest_sha256,
            dependency_paths: closure.dependency_rel_paths,
            canonical_arguments: request.arguments_summary.clone(),
            execution_context_id: request.permission_profile_id.clone(),
            working_directory,
            timeout_ms: request.timeout_ms,
            issued_at_epoch_ms,
            consent_expires_at_epoch_ms,
        }
    } else if db_runtime == "python" && PYTHON_WORKSPACE_EXECUTION_ENABLED {
        let _args = parse_workspace_script_args(&request.arguments_summary)?;
        let exe_path = installed_python_exe()?;
        let actual_exe_sha =
            sha256_hex_file(&exe_path).map_err(|_| "Runtime executable verification failed.")?;
        if !actual_exe_sha.eq_ignore_ascii_case(EXPECTED_PYTHON_313_16_SHA256) {
            return Err("Python executable SHA-256 mismatch.");
        }
        let closure = analyze_py_dependency_closure(&project_root, &request.entry_point)?;
        let working_directory = std::env::temp_dir()
            .join("macrovix-staged-python")
            .join(&request.execution_id)
            .to_string_lossy()
            .to_string();
        AuthoritativeExecutionPreview {
            preview_id,
            preview_digest: String::new(),
            actor: BROKER_ACTOR.to_string(),
            workspace_id: WORKSPACE.to_string(),
            project_id: request.project_id.clone(),
            execution_id: request.execution_id.clone(),
            runtime: "python".to_string(),
            execution_mode: "workspacePython".to_string(),
            executable_path: exe_path.to_string_lossy().to_string(),
            executable_sha256: actual_exe_sha,
            artifact_path: closure.entry_rel_path,
            artifact_sha256: closure.entry_sha256,
            source_revision: closure.source_revision,
            dependency_manifest_sha256: closure.dependency_manifest_sha256,
            dependency_paths: closure.dependency_rel_paths,
            canonical_arguments: request.arguments_summary.clone(),
            execution_context_id: request.permission_profile_id.clone(),
            working_directory,
            timeout_ms: request.timeout_ms,
            issued_at_epoch_ms,
            consent_expires_at_epoch_ms,
        }
    } else {
        return Err("Unsupported runtime for workspace execution preview.");
    };
    preview.preview_digest = compute_authoritative_preview_digest(&preview);
    Ok(preview)
}

/// Persist the durable execution process witness for a dispatched contained
/// worker before its main thread resumes (ADR-049). Runs inside the dispatch
/// `spawn_blocking` closure; a persistence failure fails the dispatch closed
/// so no contained worker is ever untracked.
fn execution_witness_persistence_hook(
    store: macrovix_database::Store,
    execution_id: String,
    witness_id_cell: Arc<AtomicI64>,
) -> impl FnOnce(u32, u64) -> Result<(), String> {
    let runtime = tokio::runtime::Handle::current();
    move |root_pid, creation_time_100ns| {
        let witness_id = runtime
            .block_on(store.record_execution_process_witness(
                &execution_id,
                root_pid,
                creation_time_100ns,
                now_unix_ms(),
            ))
            .map_err(|e| format!("Failed to persist execution process witness: {e}"))?;
        witness_id_cell.store(witness_id, Ordering::Release);
        Ok(())
    }
}

/// Finalize the durable execution process witness row after an in-session
/// termination (every dispatch path proves or attempts quiescence). A failed
/// finalize is not fatal for recovery: the row remains unfinalized and the
/// recovery resolver re-verifies the persisted identity via OS kernel exit.
async fn finalize_execution_witness_record(
    studio: &Studio,
    witness_id: i64,
    witness: Option<&WorkerTerminationWitness>,
) {
    if witness_id == 0 {
        return;
    }
    let _ = studio
        .store
        .finalize_execution_process_witness(
            witness_id,
            now_unix_ms(),
            witness.map(|w| i64::from(w.exit_code)),
            witness.is_some_and(|w| w.quiescence_proven),
            witness.map(|w| w.remaining_active_processes),
        )
        .await;
}

async fn execution_run_external_stage_b(
    studio: &Studio,
    input: StageAExecutionRunInput,
    db_runtime: &'static str,
) -> Result<ExecutionResult, &'static str> {
    if !input.operator_confirmed {
        return Err("Explicit operator confirmation is required for external runtime execution.");
    }
    let unresolved_batches = studio
        .store
        .unresolved_batch_recovery_runs(WORKSPACE)
        .await
        .map_err(|_| "Batch recovery state unavailable.")?;
    if !unresolved_batches.is_empty() {
        return Err("Execution blocked until unresolved batch UNKNOWN outcome is reconciled.");
    }
    let approved_preview_id = input
        .approved_preview_id
        .as_deref()
        .filter(|d| !d.trim().is_empty())
        .ok_or("Backend-issued previewId is required before external runtime dispatch.")?;
    let approved_preview_digest = input
        .approved_preview_digest
        .as_deref()
        .filter(|d| !d.trim().is_empty())
        .ok_or(
            "Authoritative execution preview digest is required before external runtime dispatch.",
        )?;

    // Atomically consume the backend-issued preview record under mutex (single-use,
    // concurrent-safe, replay-proof). Caller-supplied expiry is never trusted.
    let stored_preview = studio
        .execution_state
        .lock()
        .await
        .issued_previews
        .remove(approved_preview_id)
        .ok_or("Authoritative execution preview is missing, already consumed, or stale.")?;

    let now_ms = now_unix_ms();
    if now_ms > stored_preview.consent_expires_at_epoch_ms {
        return Err("Authoritative execution preview has expired; refresh preview before running.");
    }
    if let Some(caller_exp) = input.approved_preview_expires_at_epoch_ms
        && caller_exp != stored_preview.consent_expires_at_epoch_ms
    {
        return Err("Authoritative execution preview expiry mismatch.");
    }
    if stored_preview.preview_digest != approved_preview_digest {
        return Err("Authoritative execution preview digest mismatch.");
    }
    if stored_preview.actor != BROKER_ACTOR
        || stored_preview.workspace_id != WORKSPACE
        || stored_preview.project_id != input.request.project_id
        || stored_preview.execution_id != input.request.execution_id
        || stored_preview.runtime != db_runtime
    {
        return Err(
            "Authoritative execution preview binding mismatch (actor/workspace/project/execution/runtime).",
        );
    }

    let live_preview = build_authoritative_execution_preview(
        studio,
        &input.request,
        db_runtime,
        stored_preview.preview_id.clone(),
        stored_preview.issued_at_epoch_ms,
        stored_preview.consent_expires_at_epoch_ms,
    )
    .await?;
    if live_preview.preview_digest != stored_preview.preview_digest {
        return Err(
            "Authoritative execution preview no longer matches backend identity, source, dependencies, or inputs.",
        );
    }

    let project_root = {
        let services = studio.workbench_services.lock().await;
        let svc = services
            .get(&input.request.project_id)
            .ok_or("Project is not registered in the current workspace.")?;
        svc.workspace_root().to_path_buf()
    };
    let known = studio
        .store
        .workspace_known(WORKSPACE)
        .await
        .map_err(|_| "Workspace state is unavailable.")?;
    if !known {
        return Err("Workspace is not registered.");
    }
    let trust = studio
        .store
        .trust(WORKSPACE)
        .await
        .map_err(|_| "Workspace state is unavailable.")?;
    if trust != WorkspaceTrust::Trusted {
        return Err("Restricted workspaces cannot run external runtime commands.");
    }

    let now_sys = SystemTime::now();
    let Some((grant_id, _grant)) = studio
        .store
        .active_grant_with_id(BROKER_ACTOR, WORKSPACE, Scope::ExecuteRuntime, now_sys)
        .await
        .map_err(|_| "Execution authorization is unavailable.")?
    else {
        return Err("A live, unexpired execute_runtime grant is required.");
    };

    if stored_preview.execution_mode == "workspaceNodeJs" {
        return execution_run_workspace_nodejs(
            studio,
            input,
            grant_id,
            &project_root,
            stored_preview.consent_expires_at_epoch_ms,
        )
        .await;
    }
    if stored_preview.execution_mode == "workspacePython" && PYTHON_WORKSPACE_EXECUTION_ENABLED {
        return execution_run_workspace_python(
            studio,
            input,
            grant_id,
            &project_root,
            stored_preview.consent_expires_at_epoch_ms,
        )
        .await;
    }
    if stored_preview.execution_mode == "workspacePrebuiltDotNet" {
        return execution_run_workspace_dotnet(
            studio,
            input,
            grant_id,
            &project_root,
            stored_preview.consent_expires_at_epoch_ms,
        )
        .await;
    }

    let action = validate_allowlisted_action(&input.request.entry_point)?;
    let (exe_str, exe_sha, artifact_path, expected_art_sha, dep_paths) =
        resolve_allowlisted_worker(db_runtime)?;
    let exe_path = PathBuf::from(exe_str);
    let actual_exe_sha =
        sha256_hex_file(&exe_path).map_err(|_| "Runtime executable verification failed.")?;
    if !actual_exe_sha.eq_ignore_ascii_case(exe_sha) {
        return Err("Runtime executable SHA-256 mismatch.");
    }

    let staging_dir = std::env::temp_dir().join("macrovix-stageb-staging");
    let dep_refs: Vec<&Path> = dep_paths.iter().map(PathBuf::as_path).collect();
    let consent_id = input
        .consent_id
        .clone()
        .unwrap_or_else(|| format!("consent_{}", input.request.execution_id));

    let staged = StagedArtifact::stage_verified_with_runtime_and_dependencies(
        &artifact_path,
        &dep_refs,
        Some(&exe_path),
        &staging_dir,
        &consent_id,
        expected_art_sha,
    )
    .map_err(|_| "Artifact staging or dependency verification failed.")?;

    let now_ms = now_unix_ms();
    if input.consent_id.is_none() {
        studio
            .store
            .issue_runtime_consent(NewRuntimeConsent {
                consent_id: &consent_id,
                actor: BROKER_ACTOR,
                workspace_id: WORKSPACE,
                project_id: &input.request.project_id,
                grant_id,
                runtime: db_runtime,
                executable_sha256: exe_sha,
                artifact_sha256: &staged.sha256,
                dependency_manifest_sha256: &staged.dependency_manifest_sha256,
                artifact_path: &artifact_path.to_string_lossy(),
                canonical_arguments: &input.request.arguments_summary,
                context_id: &input.request.permission_profile_id,
                issued_at: now_ms,
                expires_at: stored_preview.consent_expires_at_epoch_ms,
            })
            .await
            .map_err(|_| "Could not issue backend runtime consent.")?;
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let generation = {
        let mut state = studio.execution_state.lock().await;
        state.generation_counter += 1;
        state
            .cancel_tokens
            .insert(input.request.execution_id.clone(), Arc::clone(&cancel));
        state.generation_counter
    };

    if let Err(e) = studio
        .store
        .consume_consent_and_persist_dispatch_intent(RuntimeConsentConsumeRequest {
            execution_id: &input.request.execution_id,
            consent_id: &consent_id,
            actor: BROKER_ACTOR,
            workspace_id: WORKSPACE,
            project_id: &input.request.project_id,
            runtime: db_runtime,
            executable_sha256: exe_sha,
            artifact_sha256: &staged.sha256,
            dependency_manifest_sha256: &staged.dependency_manifest_sha256,
            artifact_path: &artifact_path.to_string_lossy(),
            canonical_arguments: &input.request.arguments_summary,
            context_id: &input.request.permission_profile_id,
            staged_artifact_sha256: &staged.sha256,
            session_id: &input.request.session_id,
            generation,
            now_epoch_ms: now_ms,
        })
        .await
    {
        studio
            .execution_state
            .lock()
            .await
            .cancel_tokens
            .remove(&input.request.execution_id);
        let _ = e;
        return Err(
            "Runtime consent missing, expired, revoked, mismatched, consumed, or recovery-blocked.",
        );
    }

    let launch_path = if db_runtime == "nodejs" {
        staged.staged_path.clone()
    } else {
        artifact_path.clone()
    };
    let cmd_line = format!("\"{}\" \"{}\"", exe_path.display(), launch_path.display());
    let work_dir = staging_dir.clone();
    let exec_id = input.request.execution_id.clone();
    let timeout_ms = input.request.timeout_ms;
    let staged_sha = staged.sha256.clone();
    let cancel_bg = Arc::clone(&cancel);
    let spawn_counter = Arc::clone(
        &studio
            .execution_state
            .lock()
            .await
            .external_worker_spawn_attempts,
    );

    let runtime_permit = acquire_external_runtime_permit(studio).await?;
    let execution_witness_id = Arc::new(AtomicI64::new(0));
    let execution_witness_cell = Arc::new(Mutex::new(None::<WorkerTerminationWitness>));
    let witness_id_for_spawn = Arc::clone(&execution_witness_id);
    let witness_cell_for_spawn = Arc::clone(&execution_witness_cell);
    let witness_hook_store = studio.store.clone();
    let witness_hook_exec = exec_id.clone();
    let worker_res = tokio::task::spawn_blocking(move || {
        spawn_counter.fetch_add(1, Ordering::AcqRel);
        let mut worker = match ContainedWorker::spawn_verified_with_witness_hook(
            &exe_path,
            exe_sha,
            &launch_path,
            Some(&staged_sha),
            &cmd_line,
            &work_dir,
            8,
            256 * 1024 * 1024,
            &[],
            execution_witness_persistence_hook(
                witness_hook_store,
                witness_hook_exec,
                witness_id_for_spawn,
            ),
        ) {
            Ok(w) => w,
            Err(err) => return Err(format!("PRE_LAUNCH_FAIL:{err}")),
        };

        let frame = serde_json::json!({
            "protocolVersion": "1.0",
            "requestId": format!("req_{exec_id}"),
            "executionId": exec_id,
            "generation": generation,
            "op": action,
            "durationMs": timeout_ms.saturating_add(2000),
        });
        if let Err(err) = worker.send_line(&frame.to_string()) {
            let term = worker.terminate_and_prove_quiescence(1, Duration::from_secs(2));
            *witness_cell_for_spawn
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(term);
            return Ok((false, true, "IO_WRITE_ERROR".to_string(), err));
        }

        let start = std::time::Instant::now();
        let deadline = Duration::from_millis(u64::from(timeout_ms));
        while start.elapsed() < deadline {
            if cancel_bg.load(Ordering::Acquire) {
                let term = worker.terminate_and_prove_quiescence(1, Duration::from_secs(2));
                *witness_cell_for_spawn
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(term);
                return Ok((
                    false,
                    true,
                    "EXECUTION_CANCELLED".to_string(),
                    "External worker cancelled; Job Object terminated.".to_string(),
                ));
            }
            if action != "sleep" && action != "spawnDescendant" {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        if (action == "sleep" || action == "spawnDescendant") && start.elapsed() >= deadline {
            let term = worker.terminate_and_prove_quiescence(1, Duration::from_secs(2));
            *witness_cell_for_spawn
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(term);
            return Ok((
                false,
                true,
                "EXECUTION_TIMEOUT".to_string(),
                "External worker timed out; Job Object terminated.".to_string(),
            ));
        }

        match worker.read_json_line() {
            Ok(reply) => {
                let ok = reply["ok"].as_bool().unwrap_or(false);
                let err_code = reply["errorCode"].as_str().unwrap_or("").to_string();
                let err_msg = reply["errorMessage"].as_str().unwrap_or("").to_string();
                let term = worker.terminate_and_prove_quiescence(1, Duration::from_secs(2));
                *witness_cell_for_spawn
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(term);
                Ok((ok, false, err_code, err_msg))
            }
            Err(err) => {
                let term = worker.terminate_and_prove_quiescence(1, Duration::from_secs(2));
                *witness_cell_for_spawn
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(term);
                Ok((false, true, "PROTOCOL_ERROR".to_string(), err))
            }
        }
    })
    .await
    .map_err(|_| "External worker task panicked.")?;

    // Finalize the durable execution process witness for every in-session
    // termination path (ADR-049). Rows left unfinalized by a Studio crash are
    // resolved later via OS-verified process exit of the persisted identity.
    let execution_witness = execution_witness_cell
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    finalize_execution_witness_record(
        studio,
        execution_witness_id.load(Ordering::Acquire),
        execution_witness.as_ref(),
    )
    .await;
    drop(runtime_permit);

    studio
        .execution_state
        .lock()
        .await
        .cancel_tokens
        .remove(&input.request.execution_id);

    let staged_cleanup_path = staged.staged_path.clone();
    drop(staged);
    let _ = std::fs::remove_file(&staged_cleanup_path);

    let (lifecycle, rpc_outcome, recovery_required, error_code, error_message, raw_logs) =
        match worker_res {
            Err(pre_err) => (
                "failed".to_string(),
                "NOT_DISPATCHED".to_string(),
                false,
                "SPAWN_FAILED".to_string(),
                pre_err,
                vec!["ContainedWorker failed before launch; consent remains consumed.".to_string()],
            ),
            Ok((true, false, _, _)) => (
                "completed".to_string(),
                "SUCCEEDED".to_string(),
                false,
                String::new(),
                String::new(),
                vec![format!(
                    "Contained {db_runtime} worker completed '{action}'."
                )],
            ),
            Ok((false, false, code, msg)) => (
                "failed".to_string(),
                "FAILED".to_string(),
                false,
                if code.is_empty() {
                    "WORKER_FAILED".to_string()
                } else {
                    code
                },
                msg.clone(),
                vec![format!("Contained {db_runtime} worker failed: {msg}")],
            ),
            Ok((_, true, code, msg)) => (
                "unknown".to_string(),
                "UNKNOWN".to_string(),
                true,
                code,
                msg.clone(),
                vec![format!(
                    "Contained {db_runtime} worker entered UNKNOWN: {msg}"
                )],
            ),
        };

    if recovery_required {
        sqlx::query(
            "UPDATE execution_runs
             SET lifecycle = 'unknown', rpc_outcome = 'UNKNOWN', recovery_required = 1,
                 error_code = ?, error_message = ?, updated_at = ?
             WHERE execution_id = ?",
        )
        .bind(&error_code)
        .bind(&error_message)
        .bind(now_unix_ms())
        .bind(&input.request.execution_id)
        .execute(studio.store.pool_handle())
        .await
        .map_err(|_| "Could not persist UNKNOWN recovery state.")?;
    } else {
        studio
            .store
            .finalize_execution_run_with_logs(
                &input.request.execution_id,
                WORKSPACE,
                BROKER_ACTOR,
                generation,
                &lifecycle,
                &rpc_outcome,
                false,
                &rpc_outcome,
                &error_code,
                &error_message,
                &raw_logs,
                now_unix_ms(),
            )
            .await
            .map_err(|_| "Could not persist execution outcome.")?;
    }

    let log_len = raw_logs.len() as u32;
    Ok(ExecutionResult {
        execution_id: input.request.execution_id,
        session_id: input.request.session_id,
        runtime: input.request.runtime,
        lifecycle,
        rpc_outcome,
        provenance: format!("restricted-stage-b-{db_runtime}"),
        log_line_count: log_len,
        log_truncated: false,
        logs: raw_logs
            .into_iter()
            .enumerate()
            .map(|(i, text)| LogLine {
                sequence: (i + 1) as u32,
                text,
            })
            .collect(),
        diagnostics: Vec::new(),
        recovery_required,
        error_code,
        error_message,
    })
}

fn quote_windows_arg(arg: &str) -> String {
    let escaped = arg.replace('"', "\\\"");
    format!("\"{escaped}\"")
}

async fn execution_run_workspace_nodejs(
    studio: &Studio,
    input: StageAExecutionRunInput,
    grant_id: i64,
    project_root: &Path,
    consent_expires_at: i64,
) -> Result<ExecutionResult, &'static str> {
    let args = parse_workspace_script_args(&input.request.arguments_summary)?;
    let closure = analyze_mjs_dependency_closure(project_root, &input.request.entry_point)?;
    let exe_path = PathBuf::from(EXPECTED_NODE_EXE);
    let actual_exe_sha =
        sha256_hex_file(&exe_path).map_err(|_| "Runtime executable verification failed.")?;
    if !actual_exe_sha.eq_ignore_ascii_case(EXPECTED_NODE_SHA256) {
        return Err("Node.js executable SHA-256 mismatch.");
    }

    let staging_root = std::env::temp_dir()
        .join("macrovix-stagec-staging")
        .join(&input.request.execution_id);
    if staging_root.exists() {
        StagedWorkspaceScript::cleanup_staged_root(&staging_root);
    }

    let staged = StagedWorkspaceScript::stage_verified(&closure, Some(&exe_path), &staging_root)
        .map_err(|_| "Workspace script staging or dependency verification failed.")?;

    let consent_id = input
        .consent_id
        .clone()
        .unwrap_or_else(|| format!("consent_{}", input.request.execution_id));
    let now_ms = now_unix_ms();
    if input.consent_id.is_none() {
        studio
            .store
            .issue_runtime_consent(NewRuntimeConsent {
                consent_id: &consent_id,
                actor: BROKER_ACTOR,
                workspace_id: WORKSPACE,
                project_id: &input.request.project_id,
                grant_id,
                runtime: "nodejs",
                executable_sha256: EXPECTED_NODE_SHA256,
                artifact_sha256: &staged.entry_sha256,
                dependency_manifest_sha256: &staged.dependency_manifest_sha256,
                artifact_path: &closure.entry_rel_path,
                canonical_arguments: &input.request.arguments_summary,
                context_id: &input.request.permission_profile_id,
                issued_at: now_ms,
                expires_at: consent_expires_at,
            })
            .await
            .map_err(|_| "Could not issue backend runtime consent.")?;
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let generation = {
        let mut state = studio.execution_state.lock().await;
        state.generation_counter += 1;
        state
            .cancel_tokens
            .insert(input.request.execution_id.clone(), Arc::clone(&cancel));
        state.generation_counter
    };

    if let Err(e) = studio
        .store
        .consume_consent_and_persist_dispatch_intent(RuntimeConsentConsumeRequest {
            execution_id: &input.request.execution_id,
            consent_id: &consent_id,
            actor: BROKER_ACTOR,
            workspace_id: WORKSPACE,
            project_id: &input.request.project_id,
            runtime: "nodejs",
            executable_sha256: EXPECTED_NODE_SHA256,
            artifact_sha256: &staged.entry_sha256,
            dependency_manifest_sha256: &staged.dependency_manifest_sha256,
            artifact_path: &closure.entry_rel_path,
            canonical_arguments: &input.request.arguments_summary,
            context_id: &input.request.permission_profile_id,
            staged_artifact_sha256: &staged.entry_sha256,
            session_id: &input.request.session_id,
            generation,
            now_epoch_ms: now_ms,
        })
        .await
    {
        studio
            .execution_state
            .lock()
            .await
            .cancel_tokens
            .remove(&input.request.execution_id);
        drop(staged);
        StagedWorkspaceScript::cleanup_staged_root(&staging_root);
        let _ = e;
        return Err(
            "Runtime consent missing, expired, revoked, mismatched, consumed, or recovery-blocked.",
        );
    }

    let mut cmd_line = format!(
        "\"{}\" \"{}\"",
        exe_path.display(),
        staged.staged_entry_path.display()
    );
    if !args.is_empty() {
        for arg in &args {
            cmd_line.push(' ');
            cmd_line.push_str(&quote_windows_arg(arg));
        }
    }

    let work_dir = staged.staged_root.clone();
    let launch_path = staged.staged_entry_path.clone();
    let staged_sha = staged.entry_sha256.clone();
    let timeout_ms = input.request.timeout_ms;
    let cancel_bg = Arc::clone(&cancel);
    let spawn_counter = Arc::clone(
        &studio
            .execution_state
            .lock()
            .await
            .external_worker_spawn_attempts,
    );

    let runtime_permit = acquire_external_runtime_permit(studio).await?;
    let execution_witness_id = Arc::new(AtomicI64::new(0));
    let execution_witness_cell = Arc::new(Mutex::new(None::<WorkerTerminationWitness>));
    let witness_id_for_spawn = Arc::clone(&execution_witness_id);
    let witness_cell_for_spawn = Arc::clone(&execution_witness_cell);
    let witness_hook_store = studio.store.clone();
    let witness_hook_exec = input.request.execution_id.clone();
    let worker_res = tokio::task::spawn_blocking(move || {
        spawn_counter.fetch_add(1, Ordering::AcqRel);
        let worker = ContainedWorker::spawn_verified_with_witness_hook(
            &exe_path,
            EXPECTED_NODE_SHA256,
            &launch_path,
            Some(&staged_sha),
            &cmd_line,
            &work_dir,
            8,
            256 * 1024 * 1024,
            &[],
            execution_witness_persistence_hook(
                witness_hook_store,
                witness_hook_exec,
                witness_id_for_spawn,
            ),
        )?;
        let outcome = worker
            .wait_and_collect_output(Duration::from_millis(u64::from(timeout_ms)), &cancel_bg);
        *witness_cell_for_spawn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(outcome.witness.clone());
        Ok::<_, String>(outcome)
    })
    .await
    .map_err(|_| "Workspace script task panicked.")?;

    // Finalize the durable execution process witness for every in-session
    // termination path (ADR-049). Rows left unfinalized by a Studio crash are
    // resolved later via OS-verified process exit of the persisted identity.
    let execution_witness = execution_witness_cell
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    finalize_execution_witness_record(
        studio,
        execution_witness_id.load(Ordering::Acquire),
        execution_witness.as_ref(),
    )
    .await;
    drop(runtime_permit);

    studio
        .execution_state
        .lock()
        .await
        .cancel_tokens
        .remove(&input.request.execution_id);

    drop(staged);
    StagedWorkspaceScript::cleanup_staged_root(&staging_root);

    let mut log_buf = BoundedLogBuffer::default();
    let (lifecycle, rpc_outcome, recovery_required, error_code, error_message) = match worker_res {
        Err(pre_err) => {
            log_buf
                .push("Workspace Node.js script failed before launch; consent remains consumed.");
            (
                "failed".to_string(),
                "NOT_DISPATCHED".to_string(),
                false,
                "SPAWN_FAILED".to_string(),
                pre_err,
            )
        }
        Ok(outcome) => {
            for line in outcome.stdout_lines {
                log_buf.push(&line);
            }
            for line in outcome.stderr_lines {
                log_buf.push(&format!("[stderr] {line}"));
            }
            if outcome.cancelled {
                (
                    "unknown".to_string(),
                    "UNKNOWN".to_string(),
                    true,
                    "CANCELLED_UNKNOWN".to_string(),
                    "Workspace Node.js script cancelled; Job Object terminated.".to_string(),
                )
            } else if outcome.timed_out || !outcome.witness.quiescence_proven {
                (
                    "unknown".to_string(),
                    "UNKNOWN".to_string(),
                    true,
                    "EXECUTION_TIMEOUT".to_string(),
                    "Workspace Node.js script timed out; Job Object terminated.".to_string(),
                )
            } else if outcome.exit_code == Some(0) {
                (
                    "completed".to_string(),
                    "SUCCEEDED".to_string(),
                    false,
                    String::new(),
                    String::new(),
                )
            } else {
                let code_num = outcome.exit_code.unwrap_or(1);
                (
                    "failed".to_string(),
                    "FAILED".to_string(),
                    false,
                    "WORKER_NONZERO_EXIT".to_string(),
                    format!("Workspace Node.js script exited with code {code_num}."),
                )
            }
        }
    };

    let logs = log_buf.lines().to_vec();
    let raw_logs: Vec<String> = logs.iter().map(|l| l.text.clone()).collect();
    let log_truncated = log_buf.truncated();
    let log_len = logs.len() as u32;

    if recovery_required {
        sqlx::query(
            "UPDATE execution_runs
             SET lifecycle = 'unknown', rpc_outcome = 'UNKNOWN', recovery_required = 1,
                 error_code = ?, error_message = ?, updated_at = ?
             WHERE execution_id = ?",
        )
        .bind(&error_code)
        .bind(&error_message)
        .bind(now_unix_ms())
        .bind(&input.request.execution_id)
        .execute(studio.store.pool_handle())
        .await
        .map_err(|_| "Could not persist UNKNOWN recovery state.")?;
    } else {
        studio
            .store
            .finalize_execution_run_with_logs(
                &input.request.execution_id,
                WORKSPACE,
                BROKER_ACTOR,
                generation,
                &lifecycle,
                &rpc_outcome,
                false,
                &rpc_outcome,
                &error_code,
                &error_message,
                &raw_logs,
                now_unix_ms(),
            )
            .await
            .map_err(|_| "Could not persist workspace script execution outcome.")?;
    }

    Ok(ExecutionResult {
        execution_id: input.request.execution_id,
        session_id: input.request.session_id,
        runtime: input.request.runtime,
        lifecycle,
        rpc_outcome,
        provenance: "controlled-stage-c-nodejs-workspace".to_string(),
        log_line_count: log_len,
        log_truncated,
        logs,
        diagnostics: Vec::new(),
        recovery_required,
        error_code,
        error_message,
    })
}

async fn execution_run_workspace_python(
    studio: &Studio,
    input: StageAExecutionRunInput,
    grant_id: i64,
    project_root: &Path,
    consent_expires_at: i64,
) -> Result<ExecutionResult, &'static str> {
    if !PYTHON_WORKSPACE_EXECUTION_ENABLED {
        return Err("Python workspace execution is disabled.");
    }
    let args = parse_workspace_script_args(&input.request.arguments_summary)?;
    let closure = analyze_py_dependency_closure(project_root, &input.request.entry_point)?;
    let exe_path = installed_python_exe()?;
    let actual_exe_sha =
        sha256_hex_file(&exe_path).map_err(|_| "Runtime executable verification failed.")?;
    if !actual_exe_sha.eq_ignore_ascii_case(EXPECTED_PYTHON_313_16_SHA256) {
        return Err("Python executable SHA-256 mismatch.");
    }

    let staging_root = std::env::temp_dir()
        .join("macrovix-staged-python")
        .join(&input.request.execution_id);
    if staging_root.exists() {
        StagedWorkspaceScript::cleanup_staged_root(&staging_root);
    }

    let staged = StagedWorkspacePython::stage_verified(&closure, Some(&exe_path), &staging_root)
        .map_err(|_| "Python workspace staging or dependency verification failed.")?;

    let consent_id = input
        .consent_id
        .clone()
        .unwrap_or_else(|| format!("consent_{}", input.request.execution_id));
    let now_ms = now_unix_ms();
    if input.consent_id.is_none() {
        studio
            .store
            .issue_runtime_consent(NewRuntimeConsent {
                consent_id: &consent_id,
                actor: BROKER_ACTOR,
                workspace_id: WORKSPACE,
                project_id: &input.request.project_id,
                grant_id,
                runtime: "python",
                executable_sha256: EXPECTED_PYTHON_313_16_SHA256,
                artifact_sha256: &staged.entry_sha256,
                dependency_manifest_sha256: &staged.dependency_manifest_sha256,
                artifact_path: &closure.entry_rel_path,
                canonical_arguments: &input.request.arguments_summary,
                context_id: &input.request.permission_profile_id,
                issued_at: now_ms,
                expires_at: consent_expires_at,
            })
            .await
            .map_err(|_| "Could not issue backend runtime consent.")?;
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let generation = {
        let mut state = studio.execution_state.lock().await;
        state.generation_counter += 1;
        state
            .cancel_tokens
            .insert(input.request.execution_id.clone(), Arc::clone(&cancel));
        state.generation_counter
    };

    if let Err(e) = studio
        .store
        .consume_consent_and_persist_dispatch_intent(RuntimeConsentConsumeRequest {
            execution_id: &input.request.execution_id,
            consent_id: &consent_id,
            actor: BROKER_ACTOR,
            workspace_id: WORKSPACE,
            project_id: &input.request.project_id,
            runtime: "python",
            executable_sha256: EXPECTED_PYTHON_313_16_SHA256,
            artifact_sha256: &staged.entry_sha256,
            dependency_manifest_sha256: &staged.dependency_manifest_sha256,
            artifact_path: &closure.entry_rel_path,
            canonical_arguments: &input.request.arguments_summary,
            context_id: &input.request.permission_profile_id,
            staged_artifact_sha256: &staged.entry_sha256,
            session_id: &input.request.session_id,
            generation,
            now_epoch_ms: now_ms,
        })
        .await
    {
        studio
            .execution_state
            .lock()
            .await
            .cancel_tokens
            .remove(&input.request.execution_id);
        drop(staged);
        StagedWorkspaceScript::cleanup_staged_root(&staging_root);
        let _ = e;
        return Err(
            "Runtime consent missing, expired, revoked, mismatched, consumed, or recovery-blocked.",
        );
    }

    // -E: ignore PYTHON* env vars; -s: no user site-packages; -S: no site.py; -B: no .pyc writes
    let mut cmd_line = format!(
        "\"{}\" -E -s -S -B \"{}\"",
        exe_path.display(),
        staged.staged_entry_path.display()
    );
    if !args.is_empty() {
        for arg in &args {
            cmd_line.push(' ');
            cmd_line.push_str(&quote_windows_arg(arg));
        }
    }

    let work_dir = staged.staged_root.clone();
    let launch_path = staged.staged_entry_path.clone();
    let staged_sha = staged.entry_sha256.clone();
    let timeout_ms = input.request.timeout_ms;
    let cancel_bg = Arc::clone(&cancel);
    let spawn_counter = Arc::clone(
        &studio
            .execution_state
            .lock()
            .await
            .external_worker_spawn_attempts,
    );

    let runtime_permit = acquire_external_runtime_permit(studio).await?;
    let execution_witness_id = Arc::new(AtomicI64::new(0));
    let execution_witness_cell = Arc::new(Mutex::new(None::<WorkerTerminationWitness>));
    let witness_id_for_spawn = Arc::clone(&execution_witness_id);
    let witness_cell_for_spawn = Arc::clone(&execution_witness_cell);
    let witness_hook_store = studio.store.clone();
    let witness_hook_exec = input.request.execution_id.clone();
    let worker_res = tokio::task::spawn_blocking(move || {
        spawn_counter.fetch_add(1, Ordering::AcqRel);
        let worker = ContainedWorker::spawn_verified_with_witness_hook(
            &exe_path,
            EXPECTED_PYTHON_313_16_SHA256,
            &launch_path,
            Some(&staged_sha),
            &cmd_line,
            &work_dir,
            8,
            256 * 1024 * 1024,
            &[],
            execution_witness_persistence_hook(
                witness_hook_store,
                witness_hook_exec,
                witness_id_for_spawn,
            ),
        )?;
        let outcome = worker
            .wait_and_collect_output(Duration::from_millis(u64::from(timeout_ms)), &cancel_bg);
        *witness_cell_for_spawn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(outcome.witness.clone());
        Ok::<_, String>(outcome)
    })
    .await
    .map_err(|_| "Workspace Python script task panicked.")?;

    // Finalize the durable execution process witness for every in-session
    // termination path (ADR-049). Rows left unfinalized by a Studio crash are
    // resolved later via OS-verified process exit of the persisted identity.
    let execution_witness = execution_witness_cell
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    finalize_execution_witness_record(
        studio,
        execution_witness_id.load(Ordering::Acquire),
        execution_witness.as_ref(),
    )
    .await;
    drop(runtime_permit);

    studio
        .execution_state
        .lock()
        .await
        .cancel_tokens
        .remove(&input.request.execution_id);

    drop(staged);
    StagedWorkspaceScript::cleanup_staged_root(&staging_root);

    let mut log_buf = BoundedLogBuffer::default();
    let (lifecycle, rpc_outcome, recovery_required, error_code, error_message) = match worker_res {
        Err(pre_err) => {
            log_buf.push("Workspace Python script failed before launch; consent remains consumed.");
            (
                "failed".to_string(),
                "NOT_DISPATCHED".to_string(),
                false,
                "SPAWN_FAILED".to_string(),
                pre_err,
            )
        }
        Ok(outcome) => {
            for line in outcome.stdout_lines {
                log_buf.push(&line);
            }
            for line in outcome.stderr_lines {
                log_buf.push(&format!("[stderr] {line}"));
            }
            if outcome.cancelled {
                (
                    "unknown".to_string(),
                    "UNKNOWN".to_string(),
                    true,
                    "CANCELLED_UNKNOWN".to_string(),
                    "Workspace Python script cancelled; Job Object terminated.".to_string(),
                )
            } else if outcome.timed_out || !outcome.witness.quiescence_proven {
                (
                    "unknown".to_string(),
                    "UNKNOWN".to_string(),
                    true,
                    "EXECUTION_TIMEOUT".to_string(),
                    "Workspace Python script timed out; Job Object terminated.".to_string(),
                )
            } else if outcome.exit_code == Some(0) {
                (
                    "completed".to_string(),
                    "SUCCEEDED".to_string(),
                    false,
                    String::new(),
                    String::new(),
                )
            } else {
                let code_num = outcome.exit_code.unwrap_or(1);
                (
                    "failed".to_string(),
                    "FAILED".to_string(),
                    false,
                    "WORKER_NONZERO_EXIT".to_string(),
                    format!("Workspace Python script exited with code {code_num}."),
                )
            }
        }
    };

    let logs = log_buf.lines().to_vec();
    let raw_logs: Vec<String> = logs.iter().map(|l| l.text.clone()).collect();
    let log_truncated = log_buf.truncated();
    let log_len = logs.len() as u32;

    if recovery_required {
        sqlx::query(
            "UPDATE execution_runs
             SET lifecycle = 'unknown', rpc_outcome = 'UNKNOWN', recovery_required = 1,
                 error_code = ?, error_message = ?, updated_at = ?
             WHERE execution_id = ?",
        )
        .bind(&error_code)
        .bind(&error_message)
        .bind(now_unix_ms())
        .bind(&input.request.execution_id)
        .execute(studio.store.pool_handle())
        .await
        .map_err(|_| "Could not persist UNKNOWN recovery state.")?;
    } else {
        studio
            .store
            .finalize_execution_run_with_logs(
                &input.request.execution_id,
                WORKSPACE,
                BROKER_ACTOR,
                generation,
                &lifecycle,
                &rpc_outcome,
                false,
                &rpc_outcome,
                &error_code,
                &error_message,
                &raw_logs,
                now_unix_ms(),
            )
            .await
            .map_err(|_| "Could not persist workspace Python script execution outcome.")?;
    }

    Ok(ExecutionResult {
        execution_id: input.request.execution_id,
        session_id: input.request.session_id,
        runtime: input.request.runtime,
        lifecycle,
        rpc_outcome,
        provenance: "controlled-stage-e-python-workspace".to_string(),
        log_line_count: log_len,
        log_truncated,
        logs,
        diagnostics: Vec::new(),
        recovery_required,
        error_code,
        error_message,
    })
}

async fn execution_run_workspace_dotnet(
    studio: &Studio,
    input: StageAExecutionRunInput,
    grant_id: i64,
    project_root: &Path,
    consent_expires_at: i64,
) -> Result<ExecutionResult, &'static str> {
    let args = parse_workspace_script_args(&input.request.arguments_summary)?;
    let closure = analyze_prebuilt_dotnet_closure(project_root, &input.request.entry_point)?;
    let exe_path = PathBuf::from(EXPECTED_DOTNET_EXE);
    let actual_exe_sha =
        sha256_hex_file(&exe_path).map_err(|_| "Runtime executable verification failed.")?;
    if !actual_exe_sha.eq_ignore_ascii_case(EXPECTED_DOTNET_SHA256) {
        return Err(".NET executable SHA-256 mismatch.");
    }

    let staging_root = std::env::temp_dir()
        .join("macrovix-staged-dotnet")
        .join(&input.request.execution_id);
    if staging_root.exists() {
        StagedWorkspaceScript::cleanup_staged_root(&staging_root);
    }

    let staged = StagedPrebuiltDotnet::stage_verified(&closure, Some(&exe_path), &staging_root)
        .map_err(|_| "Prebuilt .NET staging or dependency closure verification failed.")?;

    let consent_id = input
        .consent_id
        .clone()
        .unwrap_or_else(|| format!("consent_{}", input.request.execution_id));
    let now_ms = now_unix_ms();
    if input.consent_id.is_none() {
        studio
            .store
            .issue_runtime_consent(NewRuntimeConsent {
                consent_id: &consent_id,
                actor: BROKER_ACTOR,
                workspace_id: WORKSPACE,
                project_id: &input.request.project_id,
                grant_id,
                runtime: "dotnet",
                executable_sha256: EXPECTED_DOTNET_SHA256,
                artifact_sha256: &staged.entry_sha256,
                dependency_manifest_sha256: &staged.dependency_manifest_sha256,
                artifact_path: &closure.entry_rel_path,
                canonical_arguments: &input.request.arguments_summary,
                context_id: &input.request.permission_profile_id,
                issued_at: now_ms,
                expires_at: consent_expires_at,
            })
            .await
            .map_err(|_| "Could not issue backend runtime consent.")?;
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let generation = {
        let mut state = studio.execution_state.lock().await;
        state.generation_counter += 1;
        state
            .cancel_tokens
            .insert(input.request.execution_id.clone(), Arc::clone(&cancel));
        state.generation_counter
    };

    if let Err(e) = studio
        .store
        .consume_consent_and_persist_dispatch_intent(RuntimeConsentConsumeRequest {
            execution_id: &input.request.execution_id,
            consent_id: &consent_id,
            actor: BROKER_ACTOR,
            workspace_id: WORKSPACE,
            project_id: &input.request.project_id,
            runtime: "dotnet",
            executable_sha256: EXPECTED_DOTNET_SHA256,
            artifact_sha256: &staged.entry_sha256,
            dependency_manifest_sha256: &staged.dependency_manifest_sha256,
            artifact_path: &closure.entry_rel_path,
            canonical_arguments: &input.request.arguments_summary,
            context_id: &input.request.permission_profile_id,
            staged_artifact_sha256: &staged.entry_sha256,
            session_id: &input.request.session_id,
            generation,
            now_epoch_ms: now_ms,
        })
        .await
    {
        studio
            .execution_state
            .lock()
            .await
            .cancel_tokens
            .remove(&input.request.execution_id);
        drop(staged);
        StagedWorkspaceScript::cleanup_staged_root(&staging_root);
        let _ = e;
        return Err(
            "Runtime consent missing, expired, revoked, mismatched, consumed, or recovery-blocked.",
        );
    }

    let mut cmd_line = format!(
        "\"{}\" exec --runtimeconfig \"{}\" --depsfile \"{}\" \"{}\"",
        exe_path.display(),
        staged.staged_runtimeconfig_path.display(),
        staged.staged_deps_path.display(),
        staged.staged_entry_path.display()
    );
    for arg in &args {
        cmd_line.push(' ');
        cmd_line.push_str(&quote_windows_arg(arg));
    }

    let work_dir = staged.staged_root.clone();
    let launch_path = staged.staged_entry_path.clone();
    let staged_sha = staged.entry_sha256.clone();
    let timeout_ms = input.request.timeout_ms;
    let cancel_bg = Arc::clone(&cancel);
    let spawn_counter = Arc::clone(
        &studio
            .execution_state
            .lock()
            .await
            .external_worker_spawn_attempts,
    );

    let runtime_permit = acquire_external_runtime_permit(studio).await?;
    let execution_witness_id = Arc::new(AtomicI64::new(0));
    let execution_witness_cell = Arc::new(Mutex::new(None::<WorkerTerminationWitness>));
    let witness_id_for_spawn = Arc::clone(&execution_witness_id);
    let witness_cell_for_spawn = Arc::clone(&execution_witness_cell);
    let witness_hook_store = studio.store.clone();
    let witness_hook_exec = input.request.execution_id.clone();
    let worker_res = tokio::task::spawn_blocking(move || {
        spawn_counter.fetch_add(1, Ordering::AcqRel);
        let worker = ContainedWorker::spawn_verified_with_witness_hook(
            &exe_path,
            EXPECTED_DOTNET_SHA256,
            &launch_path,
            Some(&staged_sha),
            &cmd_line,
            &work_dir,
            8,
            512 * 1024 * 1024,
            &[],
            execution_witness_persistence_hook(
                witness_hook_store,
                witness_hook_exec,
                witness_id_for_spawn,
            ),
        )?;
        let outcome = worker
            .wait_and_collect_output(Duration::from_millis(u64::from(timeout_ms)), &cancel_bg);
        *witness_cell_for_spawn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(outcome.witness.clone());
        Ok::<_, String>(outcome)
    })
    .await
    .map_err(|_| "Prebuilt .NET task panicked.")?;

    // Finalize the durable execution process witness for every in-session
    // termination path (ADR-049). Rows left unfinalized by a Studio crash are
    // resolved later via OS-verified process exit of the persisted identity.
    let execution_witness = execution_witness_cell
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    finalize_execution_witness_record(
        studio,
        execution_witness_id.load(Ordering::Acquire),
        execution_witness.as_ref(),
    )
    .await;
    drop(runtime_permit);

    studio
        .execution_state
        .lock()
        .await
        .cancel_tokens
        .remove(&input.request.execution_id);

    drop(staged);
    StagedWorkspaceScript::cleanup_staged_root(&staging_root);

    let mut log_buf = BoundedLogBuffer::default();
    let (lifecycle, rpc_outcome, recovery_required, error_code, error_message) = match worker_res {
        Err(pre_err) => {
            log_buf.push("Prebuilt .NET artifact failed before launch; consent remains consumed.");
            (
                "failed".to_string(),
                "NOT_DISPATCHED".to_string(),
                false,
                "SPAWN_FAILED".to_string(),
                pre_err,
            )
        }
        Ok(outcome) => {
            for line in outcome.stdout_lines {
                log_buf.push(&line);
            }
            for line in outcome.stderr_lines {
                log_buf.push(&format!("[stderr] {line}"));
            }
            if outcome.cancelled {
                (
                    "unknown".to_string(),
                    "UNKNOWN".to_string(),
                    true,
                    "CANCELLED_UNKNOWN".to_string(),
                    "Prebuilt .NET execution cancelled; Job Object terminated.".to_string(),
                )
            } else if outcome.timed_out || !outcome.witness.quiescence_proven {
                (
                    "unknown".to_string(),
                    "UNKNOWN".to_string(),
                    true,
                    "EXECUTION_TIMEOUT".to_string(),
                    "Prebuilt .NET execution timed out; Job Object terminated.".to_string(),
                )
            } else if outcome.exit_code == Some(0) {
                (
                    "completed".to_string(),
                    "SUCCEEDED".to_string(),
                    false,
                    String::new(),
                    String::new(),
                )
            } else {
                let code_num = outcome.exit_code.unwrap_or(1);
                (
                    "failed".to_string(),
                    "FAILED".to_string(),
                    false,
                    "WORKER_NONZERO_EXIT".to_string(),
                    format!("Prebuilt .NET execution exited with code {code_num}."),
                )
            }
        }
    };

    let logs = log_buf.lines().to_vec();
    let raw_logs: Vec<String> = logs.iter().map(|l| l.text.clone()).collect();
    let log_truncated = log_buf.truncated();
    let log_len = logs.len() as u32;

    if recovery_required {
        sqlx::query(
            "UPDATE execution_runs
             SET lifecycle = 'unknown', rpc_outcome = 'UNKNOWN', recovery_required = 1,
                 error_code = ?, error_message = ?, updated_at = ?
             WHERE execution_id = ?",
        )
        .bind(&error_code)
        .bind(&error_message)
        .bind(now_unix_ms())
        .bind(&input.request.execution_id)
        .execute(studio.store.pool_handle())
        .await
        .map_err(|_| "Could not persist UNKNOWN recovery state.")?;
    } else {
        studio
            .store
            .finalize_execution_run_with_logs(
                &input.request.execution_id,
                WORKSPACE,
                BROKER_ACTOR,
                generation,
                &lifecycle,
                &rpc_outcome,
                false,
                &rpc_outcome,
                &error_code,
                &error_message,
                &raw_logs,
                now_unix_ms(),
            )
            .await
            .map_err(|_| "Could not persist prebuilt .NET execution outcome.")?;
    }

    Ok(ExecutionResult {
        execution_id: input.request.execution_id,
        session_id: input.request.session_id,
        runtime: input.request.runtime,
        lifecycle,
        rpc_outcome,
        provenance: "controlled-stage-d-dotnet-prebuilt".to_string(),
        log_line_count: log_len,
        log_truncated,
        logs,
        diagnostics: Vec::new(),
        recovery_required,
        error_code,
        error_message,
    })
}

pub(crate) async fn execution_cancel_inner(
    studio: &Studio,
    request: ExecutionCancelRequest,
) -> Result<ExecutionCancelResult, &'static str> {
    if request.execution_id.trim().is_empty() {
        return Err("Invalid execution identifier.");
    }
    let state = studio.execution_state.lock().await;
    let accepted = if let Some(flag) = state.cancel_tokens.get(&request.execution_id) {
        flag.store(true, Ordering::Release);
        true
    } else {
        false
    };
    Ok(ExecutionCancelResult {
        execution_id: request.execution_id,
        accepted,
        lifecycle: if accepted { "cancelled" } else { "unknown" }.to_string(),
        rpc_outcome: if accepted {
            "NOT_DISPATCHED"
        } else {
            "UNKNOWN"
        }
        .to_string(),
        detail: if accepted {
            "Cancellation signal delivered.".to_string()
        } else {
            "No active matching execution found.".to_string()
        },
    })
}

pub(crate) async fn execution_status_inner(
    studio: &Studio,
    input: StageAExecutionStatusInput,
) -> Result<StageAExecutionStatusSnapshot, &'static str> {
    if input.project_id.trim().is_empty()
        || !studio
            .workbench_services
            .lock()
            .await
            .contains_key(&input.project_id)
    {
        return Err("Project is not registered in the current workspace.");
    }
    let recent = studio
        .store
        .list_execution_runs(WORKSPACE, BROKER_ACTOR, 128)
        .await
        .map_err(|_| "Execution history is unavailable.")?;
    let unresolved = studio
        .store
        .unresolved_recovery_runs(WORKSPACE)
        .await
        .map_err(|_| "Recovery state is unavailable.")?;
    let unresolved_batches = studio
        .store
        .unresolved_batch_recovery_runs(WORKSPACE)
        .await
        .map_err(|_| "Batch recovery state is unavailable.")?;
    let preview = if let Some(ref preview_req) = input.preview_request {
        let db_runtime = match preview_req.runtime.as_str() {
            "dotnet" => "dotnet",
            "nodejs" | "javascript" => "nodejs",
            "python" if PYTHON_WORKSPACE_EXECUTION_ENABLED => "python",
            _ => {
                return Err(
                    "Authoritative execution preview is only supported for allowlisted dotnet, nodejs, or python workers.",
                );
            }
        };
        let preview_id = generate_unpredictable_preview_id()?;
        let issued_at = now_unix_ms();
        let built = build_authoritative_execution_preview(
            studio,
            preview_req,
            db_runtime,
            preview_id,
            issued_at,
            issued_at + 60_000,
        )
        .await?;
        let mut state = studio.execution_state.lock().await;
        state
            .issued_previews
            .retain(|_, p| p.consent_expires_at_epoch_ms > issued_at);
        if state.issued_previews.len() >= MAX_ISSUED_PREVIEWS
            && let Some(oldest_key) = state.issued_previews.keys().next().cloned()
        {
            state.issued_previews.remove(&oldest_key);
        }
        state
            .issued_previews
            .insert(built.preview_id.clone(), built.clone());
        Some(built)
    } else {
        None
    };
    let state = studio.execution_state.lock().await;
    let mut unresolved_ids: Vec<String> = unresolved.into_iter().map(|r| r.execution_id).collect();
    for b in unresolved_batches {
        unresolved_ids.push(b.batch_id);
    }
    Ok(StageAExecutionStatusSnapshot {
        project_id: input.project_id,
        active_runs: state.manager.active_runs(),
        recovery_blocked: state.manager.recovery_blocked() || !unresolved_ids.is_empty(),
        unresolved_recovery_ids: unresolved_ids,
        recent_runs: recent
            .into_iter()
            .map(|r| StageARunSummary {
                execution_id: r.execution_id,
                runtime: r.runtime,
                lifecycle: r.lifecycle,
                rpc_outcome: r.rpc_outcome,
                recovery_required: r.recovery_required,
                error_code: r.error_code,
                log_line_count: r.log_line_count,
                log_truncated: r.log_truncated,
            })
            .collect(),
        preview,
    })
}

pub(crate) async fn debug_session_start_inner(
    studio: &Studio,
    request: DebugSessionStartRequest,
) -> Result<DebugSessionStatus, &'static str> {
    if request.runtime != "mock" && request.runtime != "vba" {
        return Err("External debug adapters require T5-05 approval.");
    }
    let (_grant_id, _auth) =
        authorize_mock_execution(studio, &request.project_id, &request.session_id, true).await?;
    let mut state = studio.execution_state.lock().await;
    state.dap.start(&request)
}

pub(crate) async fn debug_session_step_inner(
    studio: &Studio,
    input: StageADebugStepInput,
) -> Result<DebugSessionStatus, &'static str> {
    let (_grant_id, _auth) =
        authorize_mock_execution(studio, &input.project_id, &input.step.session_id, true).await?;
    let mut state = studio.execution_state.lock().await;
    if input.step.action == "setBreakpoints" {
        let bps = input
            .breakpoints
            .ok_or("setBreakpoints action requires typed breakpoints array.")?;
        return state.dap.set_breakpoints(&input.step.session_id, bps);
    }
    state.dap.step(&input.step)
}

pub(crate) async fn batch_run_inner(
    studio: &Studio,
    input: StageABatchRunInput,
) -> Result<BatchRunResult, &'static str> {
    if input.request.runtime != "mock" {
        return Err("Stage A batch execution is restricted to runtime = 'mock'.");
    }
    let (_grant_id, auth) = authorize_mock_execution(
        studio,
        &input.request.project_id,
        "batch-session",
        input.operator_confirmed,
    )
    .await?;
    let existing: BTreeSet<String> = input.existing_outputs.into_iter().collect();
    let cancel = AtomicBool::new(false);
    let result = run_mock_batch(&input.request, &existing, &auth, &cancel)?;

    let mut persisted_items = Vec::with_capacity(input.request.items.len());
    for (idx, (req_item, res_item)) in input
        .request
        .items
        .iter()
        .zip(result.results.iter())
        .enumerate()
    {
        let (rpc_outcome, recovery_required) = match res_item.outcome.as_str() {
            "completed" => ("SUCCEEDED", false),
            "unknown" => ("UNKNOWN", true),
            "failed" => ("FAILED", false),
            _ => ("NOT_DISPATCHED", false),
        };
        persisted_items.push(BatchItemPersistence {
            item_id: &req_item.item_id,
            execution_id: None,
            item_order: idx as i64,
            source_path: &req_item.source_path,
            output_path: &req_item.output_path,
            collision_policy: &input.request.collision_policy,
            lifecycle: &res_item.outcome,
            rpc_outcome,
            partial_completion: result.failed_count > 0 && result.completed_count > 0,
            recovery_required,
            detail: &res_item.detail,
        });
    }

    studio
        .store
        .persist_batch_run(
            &result.batch_id,
            WORKSPACE,
            &input.request.project_id,
            BROKER_ACTOR,
            "mock",
            &input.request.collision_policy,
            i64::from(result.completed_count),
            i64::from(result.failed_count),
            now_unix_ms(),
            &persisted_items,
        )
        .await
        .map_err(|_| "Could not persist batch run records.")?;

    Ok(result)
}

#[tauri::command]
pub async fn execution_run(
    studio: State<'_, Studio>,
    request: StageAExecutionRunInput,
) -> Result<ExecutionResult, &'static str> {
    execution_run_inner(&studio, request).await
}

#[tauri::command]
pub async fn execution_cancel(
    studio: State<'_, Studio>,
    request: ExecutionCancelRequest,
) -> Result<ExecutionCancelResult, &'static str> {
    execution_cancel_inner(&studio, request).await
}

#[tauri::command]
pub async fn execution_status(
    studio: State<'_, Studio>,
    request: StageAExecutionStatusInput,
) -> Result<StageAExecutionStatusSnapshot, &'static str> {
    execution_status_inner(&studio, request).await
}

#[tauri::command]
pub async fn debug_session_start(
    studio: State<'_, Studio>,
    request: DebugSessionStartRequest,
) -> Result<DebugSessionStatus, &'static str> {
    debug_session_start_inner(&studio, request).await
}

#[tauri::command]
pub async fn debug_session_step(
    studio: State<'_, Studio>,
    request: StageADebugStepInput,
) -> Result<DebugSessionStatus, &'static str> {
    debug_session_step_inner(&studio, request).await
}

#[tauri::command]
pub async fn batch_run(
    studio: State<'_, Studio>,
    request: StageABatchRunInput,
) -> Result<BatchRunResult, &'static str> {
    batch_run_inner(&studio, request).await
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchExternalItemInput {
    pub item_id: String,
    pub runtime: String,
    pub entry_point: String,
    pub timeout_ms: u32,
    pub arguments_summary: String,
    pub broker_output_path: Option<String>,
    /// Backend-issued per-item authoritative preview identifier (required before dispatch).
    #[serde(default)]
    pub approved_preview_id: Option<String>,
    /// Digest matching the backend-issued authoritative preview for this exact item.
    #[serde(default)]
    pub approved_preview_digest: Option<String>,
    /// Optional preview expiry echo verified against backend state.
    #[serde(default)]
    pub approved_preview_expires_at_epoch_ms: Option<i64>,
    /// Optional explicit single-use runtime consent id bound uniquely to this item.
    #[serde(default)]
    pub consent_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchExternalRunInput {
    pub project_id: String,
    pub batch_id: String,
    pub max_concurrency: usize,
    pub operator_confirmed: bool,
    pub collision_policy: String,
    pub existing_outputs: Vec<String>,
    pub items: Vec<BatchExternalItemInput>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchExternalItemOutcomeDto {
    pub item_id: String,
    pub runtime: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consent_id: Option<String>,
    pub lifecycle: String,
    pub rpc_outcome: String,
    pub recovery_required: bool,
    pub error_code: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchExternalRunOutput {
    pub batch_id: String,
    pub halted_on_unknown: bool,
    pub outcomes: Vec<BatchExternalItemOutcomeDto>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ExternalBatchPolicy {
    pub external_batch_enabled: bool,
}

impl ExternalBatchPolicy {
    pub(crate) const fn production() -> Self {
        Self {
            external_batch_enabled:
                macrovix_execution_manager::external_batch::EXTERNAL_BATCH_ENABLED,
        }
    }
}

#[derive(Debug)]
struct PreparedBatchItem {
    item_order: usize,
    item_id: String,
    db_runtime: &'static str,
    protocol_runtime: String,
    execution_id: String,
    consent_id: Option<String>,
    effective_consent_id: String,
    entry_point: String,
    timeout_ms: u32,
    arguments_summary: String,
    normalized_output_path: String,
    approved_preview_id: String,
    approved_preview_digest: String,
    approved_preview_expires_at_epoch_ms: Option<i64>,
}

struct DispatchedBatchCompletion {
    item_order: usize,
    item_id: String,
    db_runtime: &'static str,
    protocol_runtime: String,
    execution_id: String,
    effective_consent_id: String,
    result: Result<ExecutionResult, &'static str>,
}

struct BatchCoordinatorState<'a> {
    studio: &'a Studio,
    batch_id: &'a str,
    outcomes: Vec<Option<BatchExternalItemOutcomeDto>>,
    halted_on_unknown: bool,
    any_recovery_required: bool,
    stop_dispatch: bool,
    halt_reason: Option<(&'static str, &'static str)>,
    completed_count: i64,
    failed_count: i64,
}

impl<'a> BatchCoordinatorState<'a> {
    async fn record_non_dispatched(
        &mut self,
        item_order: usize,
        item_id: String,
        protocol_runtime: String,
        lifecycle: &'static str,
        error_code: &'static str,
        detail: &'static str,
    ) -> Result<(), &'static str> {
        self.studio
            .store
            .update_external_batch_item(ExternalBatchItemUpdate {
                batch_id: self.batch_id,
                item_id: &item_id,
                execution_id: None,
                consent_id: None,
                lifecycle,
                rpc_outcome: "NOT_DISPATCHED",
                partial_completion: self.completed_count > 0 && self.failed_count > 0,
                recovery_required: false,
                detail,
            })
            .await
            .map_err(|_| "Could not persist non-dispatched external batch item.")?;
        self.outcomes[item_order] = Some(BatchExternalItemOutcomeDto {
            item_id,
            runtime: protocol_runtime,
            execution_id: None,
            consent_id: None,
            lifecycle: lifecycle.to_string(),
            rpc_outcome: "NOT_DISPATCHED".to_string(),
            recovery_required: false,
            error_code: error_code.to_string(),
        });
        Ok(())
    }

    async fn record_completion(
        &mut self,
        comp: DispatchedBatchCompletion,
    ) -> Result<(), &'static str> {
        let dto = match comp.result {
            Ok(res) => {
                if res.rpc_outcome == "UNKNOWN" || res.recovery_required {
                    self.halted_on_unknown = true;
                    self.any_recovery_required = true;
                    self.stop_dispatch = true;
                    self.halt_reason = Some((
                        "HALTED_ON_UNKNOWN",
                        "Halted due to prior UNKNOWN recovery state.",
                    ));
                }
                if res.lifecycle == "completed" {
                    self.completed_count += 1;
                } else {
                    self.failed_count += 1;
                }
                let detail = if res.error_message.is_empty() {
                    res.provenance
                } else {
                    res.error_message
                };
                self.studio
                    .store
                    .update_external_batch_item(ExternalBatchItemUpdate {
                        batch_id: self.batch_id,
                        item_id: &comp.item_id,
                        execution_id: Some(&comp.execution_id),
                        consent_id: Some(&comp.effective_consent_id),
                        lifecycle: &res.lifecycle,
                        rpc_outcome: &res.rpc_outcome,
                        partial_completion: self.failed_count > 0 && self.completed_count > 0,
                        recovery_required: res.recovery_required,
                        detail: &detail,
                    })
                    .await
                    .map_err(|_| "Could not persist external batch item completion.")?;
                let persisted = self
                    .studio
                    .store
                    .list_batch_items(self.batch_id)
                    .await
                    .ok()
                    .and_then(|rows| rows.into_iter().find(|r| r.item_id == comp.item_id));
                BatchExternalItemOutcomeDto {
                    item_id: comp.item_id,
                    runtime: comp.protocol_runtime,
                    execution_id: persisted.as_ref().and_then(|r| r.execution_id.clone()),
                    consent_id: persisted.and_then(|r| r.consent_id),
                    lifecycle: res.lifecycle,
                    rpc_outcome: res.rpc_outcome,
                    recovery_required: res.recovery_required,
                    error_code: res.error_code,
                }
            }
            Err(err_msg) => {
                self.failed_count += 1;
                self.studio
                    .store
                    .update_external_batch_item(ExternalBatchItemUpdate {
                        batch_id: self.batch_id,
                        item_id: &comp.item_id,
                        execution_id: Some(&comp.execution_id),
                        consent_id: Some(&comp.effective_consent_id),
                        lifecycle: "failed",
                        rpc_outcome: "NOT_DISPATCHED",
                        partial_completion: self.completed_count > 0,
                        recovery_required: false,
                        detail: err_msg,
                    })
                    .await
                    .map_err(|_| "Could not persist pre-dispatch batch item refusal.")?;
                BatchExternalItemOutcomeDto {
                    item_id: comp.item_id,
                    runtime: comp.protocol_runtime,
                    execution_id: None,
                    consent_id: None,
                    lifecycle: "failed".to_string(),
                    rpc_outcome: "NOT_DISPATCHED".to_string(),
                    recovery_required: false,
                    error_code: "DISPATCH_REFUSED".to_string(),
                }
            }
        };
        let _ = comp.db_runtime;
        self.outcomes[comp.item_order] = Some(dto);
        Ok(())
    }
}

fn prepare_external_batch_items(
    request: &BatchExternalRunInput,
    issued_previews: &BTreeMap<String, AuthoritativeExecutionPreview>,
    now_ms: i64,
) -> Result<Vec<PreparedBatchItem>, &'static str> {
    let mut seen_item_ids = BTreeSet::new();
    let mut seen_preview_ids = BTreeSet::new();
    let mut seen_consent_ids = BTreeSet::new();
    let mut prepared_items = Vec::with_capacity(request.items.len());

    for (idx, item) in request.items.iter().enumerate() {
        validate_build_identifier(&item.item_id)?;
        if !seen_item_ids.insert(item.item_id.as_str()) {
            return Err("Duplicate item_id in external batch.");
        }
        if item.timeout_ms == 0 || item.timeout_ms > 300_000 {
            return Err("External batch item timeout must be between 1 and 300000 ms.");
        }
        let db_runtime = match item.runtime.as_str() {
            "dotnet" => "dotnet",
            "nodejs" | "javascript" => "nodejs",
            "python" if PYTHON_WORKSPACE_EXECUTION_ENABLED => "python",
            _ => {
                return Err(
                    "External batch items only support allowlisted dotnet, nodejs, or enabled python runtimes.",
                );
            }
        };
        let normalized_out = match item.broker_output_path.as_deref() {
            Some(path) => normalize_workspace_rel_source_path(path)
                .map_err(|_| "Batch item brokerOutputPath must be a valid relative path.")?,
            None => String::new(),
        };
        let preview_id = item
            .approved_preview_id
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .ok_or(
                "Per-item backend-issued approvedPreviewId is required for external batch dispatch.",
            )?;
        let preview_digest = item
            .approved_preview_digest
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .ok_or("Per-item approvedPreviewDigest is required for external batch dispatch.")?;
        if !seen_preview_ids.insert(preview_id) {
            return Err(
                "Each batch item requires a distinct authoritative preview (wildcard/shared preview refused).",
            );
        }
        if let Some(cid) = item.consent_id.as_deref() {
            if cid.trim().is_empty() {
                return Err("Batch item consentId cannot be blank.");
            }
            if !seen_consent_ids.insert(cid) {
                return Err("Duplicate per-item consentId in external batch.");
            }
        }
        let execution_id = format!("batch_{}_{}", request.batch_id, item.item_id);
        if execution_id.len() > 128 {
            return Err("Derived batch item execution_id exceeds 128 characters.");
        }

        let stored_preview = issued_previews
            .get(preview_id)
            .ok_or("Per-item authoritative execution preview is missing, consumed, or stale.")?;
        if now_ms > stored_preview.consent_expires_at_epoch_ms {
            return Err("Per-item authoritative execution preview has expired.");
        }
        if let Some(caller_exp) = item.approved_preview_expires_at_epoch_ms
            && caller_exp != stored_preview.consent_expires_at_epoch_ms
        {
            return Err("Per-item authoritative execution preview expiry mismatch.");
        }
        if stored_preview.preview_digest != preview_digest {
            return Err("Per-item authoritative execution preview digest mismatch.");
        }
        // ADR-050 (F3-R1 qualification discovery, deviation from ADR-047 as
        // written): for synthetic-action items the issued preview binds the
        // allowlisted worker artifact path, not the action name, so compare the
        // preview's artifact against the worker path the synthetic preview
        // carries (mirroring build_authoritative_execution_preview). Comparing
        // against item.entry_point here would structurally refuse every
        // synthetic batch item ("sleep", "fail", ...).
        let expected_artifact_path = if matches!(db_runtime, "dotnet" | "nodejs")
            && validate_allowlisted_action(&item.entry_point).is_ok()
        {
            resolve_allowlisted_worker(db_runtime)?
                .2
                .to_string_lossy()
                .into_owned()
        } else {
            item.entry_point.clone()
        };
        if stored_preview.actor != BROKER_ACTOR
            || stored_preview.workspace_id != WORKSPACE
            || stored_preview.project_id != request.project_id
            || stored_preview.execution_id != execution_id
            || stored_preview.runtime != db_runtime
            || stored_preview.artifact_path != expected_artifact_path
            || stored_preview.canonical_arguments != item.arguments_summary
            || stored_preview.timeout_ms != item.timeout_ms
        {
            return Err(
                "Per-item authoritative execution preview binding mismatch (project/execution/runtime/entry/args/timeout).",
            );
        }

        let effective_consent_id = item
            .consent_id
            .clone()
            .unwrap_or_else(|| format!("consent_{execution_id}"));
        prepared_items.push(PreparedBatchItem {
            item_order: idx,
            item_id: item.item_id.clone(),
            db_runtime,
            protocol_runtime: item.runtime.clone(),
            execution_id,
            consent_id: item.consent_id.clone(),
            effective_consent_id,
            entry_point: item.entry_point.clone(),
            timeout_ms: item.timeout_ms,
            arguments_summary: item.arguments_summary.clone(),
            normalized_output_path: normalized_out,
            approved_preview_id: preview_id.to_string(),
            approved_preview_digest: preview_digest.to_string(),
            approved_preview_expires_at_epoch_ms: item.approved_preview_expires_at_epoch_ms,
        });
    }

    Ok(prepared_items)
}

pub(crate) async fn batch_external_run_inner(
    studio: &Studio,
    request: BatchExternalRunInput,
    policy: ExternalBatchPolicy,
) -> Result<BatchExternalRunOutput, &'static str> {
    if !policy.external_batch_enabled {
        return Err("External batch execution is disabled.");
    }
    if !request.operator_confirmed {
        return Err("Explicit batch confirmation is required.");
    }
    validate_build_identifier(&request.batch_id)?;
    if request.items.is_empty() || request.items.len() > MAX_BATCH_ITEMS {
        return Err("External batch requires between 1 and 256 items.");
    }
    if request.max_concurrency == 0 || request.max_concurrency > MAX_EXTERNAL_BATCH_CONCURRENCY {
        return Err("External batch concurrency exceeds maximum of 2.");
    }
    if !matches!(request.collision_policy.as_str(), "fail" | "skip" | "stop") {
        return Err("External batch collision policy must be 'fail', 'skip', or 'stop'.");
    }

    if request.project_id.trim().is_empty()
        || !studio
            .workbench_services
            .lock()
            .await
            .contains_key(&request.project_id)
    {
        return Err("Project is not registered in the current workspace.");
    }

    let known = studio
        .store
        .workspace_known(WORKSPACE)
        .await
        .map_err(|_| "Workspace state is unavailable.")?;
    if !known {
        return Err("Workspace is not registered.");
    }
    let trust = studio
        .store
        .trust(WORKSPACE)
        .await
        .map_err(|_| "Workspace state is unavailable.")?;
    if trust != WorkspaceTrust::Trusted {
        return Err("Restricted workspaces cannot run external batch commands.");
    }

    let now_sys = SystemTime::now();
    if studio
        .store
        .active_grant_with_id(BROKER_ACTOR, WORKSPACE, Scope::ExecuteRuntime, now_sys)
        .await
        .map_err(|_| "Execution authorization is unavailable.")?
        .is_none()
    {
        return Err("A live, unexpired execute_runtime grant is required.");
    }

    let unresolved_exec = studio
        .store
        .unresolved_recovery_runs(WORKSPACE)
        .await
        .map_err(|_| "Execution recovery state unavailable.")?;
    let unresolved_batches = studio
        .store
        .unresolved_batch_recovery_runs(WORKSPACE)
        .await
        .map_err(|_| "Batch recovery state unavailable.")?;
    let unresolved_builds = studio
        .store
        .unresolved_build_recovery_runs(WORKSPACE)
        .await
        .map_err(|_| "Build recovery state unavailable.")?;
    let unresolved_debug = studio
        .store
        .unresolved_debug_recovery_sessions(WORKSPACE)
        .await
        .map_err(|_| "Debug recovery state unavailable.")?;
    if !unresolved_exec.is_empty()
        || !unresolved_batches.is_empty()
        || !unresolved_builds.is_empty()
        || !unresolved_debug.is_empty()
    {
        return Err("External batch blocked until all unresolved recovery gates are reconciled.");
    }

    let mut existing_outputs = BTreeSet::new();
    for out in &request.existing_outputs {
        let normalized = normalize_workspace_rel_source_path(out)
            .map_err(|_| "Existing broker output path must be a valid relative path.")?;
        existing_outputs.insert(normalized);
    }

    let now_ms = now_unix_ms();
    let batch_cancel = Arc::new(AtomicBool::new(false));
    let prepared_items = {
        let mut state = studio.execution_state.lock().await;
        if state.cancel_tokens.contains_key(&request.batch_id) {
            return Err("Duplicate active batch identifier.");
        }
        let items = prepare_external_batch_items(&request, &state.issued_previews, now_ms)?;
        state
            .cancel_tokens
            .insert(request.batch_id.clone(), Arc::clone(&batch_cancel));
        items
    };

    let first_rt = prepared_items[0].db_runtime;
    let batch_runtime = if prepared_items.iter().all(|i| i.db_runtime == first_rt) {
        first_rt
    } else {
        "mixed"
    };
    let init_items: Vec<ExternalBatchItemInit<'_>> = prepared_items
        .iter()
        .map(|i| ExternalBatchItemInit {
            item_id: &i.item_id,
            runtime: i.db_runtime,
            item_order: i.item_order as i64,
            source_path: &i.entry_point,
            output_path: &i.normalized_output_path,
        })
        .collect();

    if let Err(err) = studio
        .store
        .create_external_batch_run(
            &request.batch_id,
            WORKSPACE,
            &request.project_id,
            BROKER_ACTOR,
            batch_runtime,
            &request.collision_policy,
            request.max_concurrency as i64,
            now_ms,
            &init_items,
        )
        .await
    {
        studio
            .execution_state
            .lock()
            .await
            .cancel_tokens
            .remove(&request.batch_id);
        let _ = err;
        return Err("Could not persist external batch run or recovery blocks dispatch.");
    }

    let mut coord = BatchCoordinatorState {
        studio,
        batch_id: &request.batch_id,
        outcomes: vec![None; prepared_items.len()],
        halted_on_unknown: false,
        any_recovery_required: false,
        stop_dispatch: false,
        halt_reason: None,
        completed_count: 0,
        failed_count: 0,
    };
    let mut claimed_outputs = existing_outputs;

    let session_id = format!("batch_{}", request.batch_id);
    let mut wave: Vec<PreparedBatchItem> = Vec::with_capacity(request.max_concurrency);
    let mut iter = prepared_items.into_iter().peekable();

    while iter.peek().is_some() {
        wave.clear();
        while wave.len() < request.max_concurrency {
            let Some(item) = iter.next() else {
                break;
            };

            if batch_cancel.load(Ordering::Acquire) {
                coord.stop_dispatch = true;
                coord.halt_reason.get_or_insert((
                    "CANCELLED_BEFORE_DISPATCH",
                    "Batch cancelled before item dispatch.",
                ));
            }

            if coord.stop_dispatch {
                let (code, detail) = coord.halt_reason.unwrap_or((
                    "HALTED_ON_UNKNOWN",
                    "Halted due to prior UNKNOWN recovery state.",
                ));
                let lifecycle = if code == "CANCELLED_BEFORE_DISPATCH" {
                    "cancelled"
                } else {
                    "skipped"
                };
                coord
                    .record_non_dispatched(
                        item.item_order,
                        item.item_id,
                        item.protocol_runtime,
                        lifecycle,
                        code,
                        detail,
                    )
                    .await?;
                continue;
            }

            if !item.normalized_output_path.is_empty()
                && !claimed_outputs.insert(item.normalized_output_path.clone())
            {
                let lifecycle = if request.collision_policy == "skip" {
                    "skipped"
                } else {
                    coord.failed_count += 1;
                    "failed"
                };
                if request.collision_policy == "stop" {
                    coord.stop_dispatch = true;
                    coord.halt_reason = Some((
                        "STOPPED_ON_COLLISION",
                        "Batch stopped after broker output collision.",
                    ));
                }
                coord
                    .record_non_dispatched(
                        item.item_order,
                        item.item_id,
                        item.protocol_runtime,
                        lifecycle,
                        "BROKER_OUTPUT_COLLISION",
                        "Broker-managed output collision refused.",
                    )
                    .await?;
                continue;
            }

            studio
                .store
                .mark_external_batch_item_running(&request.batch_id, &item.item_id)
                .await
                .map_err(|_| "Could not mark batch item as running.")?;
            wave.push(item);
        }

        if wave.is_empty() {
            continue;
        }

        let dispatch_item = |item: PreparedBatchItem| {
            let project_id = request.project_id.clone();
            let sess_id = session_id.clone();
            async move {
                let exec_req = ExecutionRequest {
                    schema_version: 1,
                    execution_id: item.execution_id.clone(),
                    project_id,
                    session_id: sess_id,
                    runtime: item.protocol_runtime.clone(),
                    entry_point: item.entry_point,
                    timeout_ms: item.timeout_ms,
                    permission_profile_id: "prof_batch".to_string(),
                    arguments_summary: item.arguments_summary,
                };
                let result = execution_run_inner(
                    studio,
                    StageAExecutionRunInput {
                        request: exec_req,
                        operator_confirmed: true,
                        consent_id: item.consent_id,
                        approved_preview_id: Some(item.approved_preview_id),
                        approved_preview_digest: Some(item.approved_preview_digest),
                        approved_preview_expires_at_epoch_ms: item
                            .approved_preview_expires_at_epoch_ms,
                    },
                )
                .await;
                DispatchedBatchCompletion {
                    item_order: item.item_order,
                    item_id: item.item_id,
                    db_runtime: item.db_runtime,
                    protocol_runtime: item.protocol_runtime,
                    execution_id: item.execution_id,
                    effective_consent_id: item.effective_consent_id,
                    result,
                }
            }
        };

        // Drive all tasks in the bounded wave to completion with `tokio::join!` so no future
        // is left half-polled while holding SQLite pool connections.
        if wave.len() == 1 {
            let a = wave.remove(0);
            let comp_a = dispatch_item(a).await;
            coord.record_completion(comp_a).await?;
        } else {
            let a = wave.remove(0);
            let b = wave.remove(0);
            let (comp_a, comp_b) = tokio::join!(dispatch_item(a), dispatch_item(b));
            coord.record_completion(comp_a).await?;
            coord.record_completion(comp_b).await?;
        }
    }

    studio
        .execution_state
        .lock()
        .await
        .cancel_tokens
        .remove(&request.batch_id);

    let any_unknown = coord.halted_on_unknown || coord.any_recovery_required;
    let final_lifecycle = if any_unknown {
        "unknown"
    } else if batch_cancel.load(Ordering::Acquire) && coord.completed_count == 0 {
        "cancelled"
    } else if coord.failed_count > 0 {
        "failed"
    } else {
        "completed"
    };

    studio
        .store
        .finalize_external_batch_run(
            &request.batch_id,
            WORKSPACE,
            BROKER_ACTOR,
            final_lifecycle,
            any_unknown,
            any_unknown,
            coord.completed_count,
            coord.failed_count,
            now_unix_ms(),
        )
        .await
        .map_err(|_| "Could not finalize external batch run.")?;

    let final_outcomes = coord
        .outcomes
        .into_iter()
        .map(|o| o.ok_or("Missing external batch item outcome."))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(BatchExternalRunOutput {
        batch_id: request.batch_id,
        halted_on_unknown: any_unknown,
        outcomes: final_outcomes,
    })
}

#[tauri::command]
pub async fn batch_external_run(
    studio: tauri::State<'_, Studio>,
    request: BatchExternalRunInput,
) -> Result<BatchExternalRunOutput, &'static str> {
    batch_external_run_inner(&studio, request, ExternalBatchPolicy::production()).await
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionResolveRecoveryInput {
    pub execution_id: String,
    pub operator_confirmed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionResolveRecoveryOutput {
    pub execution_id: String,
    pub resolved: bool,
    pub historical_lifecycle: String,
    pub evidence_kind: String,
    pub evidence_digest: String,
    pub resolved_at: i64,
}

/// Operator-gated recovery resolution for interrupted external execution runs
/// (ADR-049). Deliberately NOT gated on any feature dispatch flag: recovery
/// must remain possible while external runtimes stay disabled, mirroring
/// `build_workspace_resolve_recovery` and `debug_external_resolve_recovery`.
#[tauri::command]
pub async fn execution_resolve_recovery(
    studio: tauri::State<'_, Studio>,
    request: ExecutionResolveRecoveryInput,
) -> Result<ExecutionResolveRecoveryOutput, &'static str> {
    execution_resolve_recovery_inner(&studio, &request.execution_id, request.operator_confirmed)
        .await
}

async fn execution_resolve_recovery_inner(
    studio: &Studio,
    execution_id: &str,
    operator_confirmed: bool,
) -> Result<ExecutionResolveRecoveryOutput, &'static str> {
    if !operator_confirmed {
        return Err("Explicit operator execution recovery confirmation is required.");
    }
    validate_build_identifier(execution_id)?;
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
        return Err("Restricted workspaces cannot resolve execution recovery.");
    }
    let Some((_grant_id, _grant)) = studio
        .store
        .active_grant_with_id(
            BROKER_ACTOR,
            WORKSPACE,
            Scope::ExecuteRuntime,
            SystemTime::now(),
        )
        .await
        .map_err(|_| "Execution authorization unavailable.")?
    else {
        return Err("A live, unexpired execute_runtime grant is required.");
    };
    {
        let state = studio.execution_state.lock().await;
        if state.cancel_tokens.contains_key(execution_id) {
            return Err("Cannot resolve recovery while execution is still active.");
        }
    }

    let row = studio
        .store
        .get_execution_run(execution_id, WORKSPACE)
        .await
        .map_err(|_| "Execution run record unavailable.")?
        .ok_or("Execution run record not found.")?;
    if row.workspace_id != WORKSPACE || row.actor != BROKER_ACTOR {
        return Err("Execution run does not belong to the active workspace or actor.");
    }

    let witnesses = studio
        .store
        .list_execution_process_witnesses(execution_id)
        .await
        .map_err(|_| "Execution process witnesses unavailable.")?;
    if witnesses.is_empty() {
        return Err("Cannot resolve recovery without a durable execution process witness.");
    }
    let now = now_unix_ms();
    const STILL_ACTIVE: i64 = 259;
    let proven = |w: &macrovix_database::execution::ExecutionProcessWitnessRecord| {
        w.exited_at.is_some()
            && w.quiescence_proven
            && w.remaining_active_processes == Some(0)
            && w.exit_code.is_some_and(|code| code != STILL_ACTIVE)
    };
    let all_proven = witnesses.iter().all(&proven);
    let token = if all_proven {
        let last = witnesses.last().expect("witnesses verified non-empty");
        let code = last
            .exit_code
            .and_then(|c| u32::try_from(c).ok())
            .ok_or("Durable execution witness carries an invalid exit code.")?;
        RecoveryWitnessToken::from_root_exit_witness(
            execution_id,
            "job_object_quiescence_witness",
            last.root_pid,
            last.creation_time_100ns,
            Some(code),
        )
        .map_err(|_| "Execution recovery evidence construction failed.")?
    } else {
        // Crash window / unproven termination: every unproven witness identity
        // must be OS-verified as definitively exited before the operator
        // confirmation-backed resolution is minted (ADR-049).
        for w in &witnesses {
            if proven(w) {
                continue;
            }
            match verify_process_identity_exited(w.root_pid, w.creation_time_100ns) {
                Ok(ProcessExitVerification::Exited { .. })
                | Ok(ProcessExitVerification::NotFound) => {}
                Ok(ProcessExitVerification::PidReused { .. }) => {
                    return Err(
                        "Cannot resolve recovery: process identity was reused; exit cannot be verified.",
                    );
                }
                Ok(ProcessExitVerification::StillActive) => {
                    return Err(
                        "Cannot resolve recovery: contained execution worker is still active.",
                    );
                }
                Err(_) => return Err("Execution process exit verification failed."),
            }
        }
        let last = witnesses.last().expect("witnesses verified non-empty");
        RecoveryWitnessToken::from_root_exit_witness(
            execution_id,
            "os_kernel_process_exit_verified",
            last.root_pid,
            last.creation_time_100ns,
            None,
        )
        .map_err(|_| "Execution recovery evidence construction failed.")?
    };

    studio
        .store
        .resolve_execution_recovery(WORKSPACE, BROKER_ACTOR, &token, now)
        .await
        .map_err(|_| "Could not persist execution recovery resolution.")?;

    Ok(ExecutionResolveRecoveryOutput {
        execution_id: execution_id.to_string(),
        resolved: true,
        historical_lifecycle: row.lifecycle.clone(),
        evidence_kind: token.evidence_kind().to_string(),
        evidence_digest: token.evidence_digest().to_string(),
        resolved_at: now,
    })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchExternalResolveRecoveryInput {
    pub batch_id: String,
    pub operator_confirmed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchExternalResolveRecoveryOutput {
    pub batch_id: String,
    pub resolved: bool,
    pub historical_lifecycle: String,
    pub halted_on_unknown: bool,
    pub evidence_digest: String,
    pub resolved_at: i64,
}

/// Operator-gated recovery resolution for interrupted external batch runs
/// (ADR-050). Deliberately NOT gated on `EXTERNAL_BATCH_ENABLED`: recovery
/// cleanup must remain possible while external batch dispatch stays disabled,
/// mirroring `execution_resolve_recovery`, `build_workspace_resolve_recovery`,
/// and `debug_external_resolve_recovery`.
///
/// The durable evidence chain is the per-execution `execution_recovery_resolutions`
/// rows the store requires for every linked interrupted execution; batch
/// clearance itself is recorded by clearing `recovery_required` on
/// `batch_runs`/`batch_items` (the historical `unknown` lifecycle is preserved).
/// `quiescence_confirmed` is grounded by the store's transactional re-checks:
/// no items remain queued or running and all linked execution recoveries are
/// resolved, so every contained worker identity is accounted for by kind A
/// proven-quiescence witnesses or kind B OS-verified exits.
#[tauri::command]
pub async fn batch_external_resolve_recovery(
    studio: tauri::State<'_, Studio>,
    request: BatchExternalResolveRecoveryInput,
) -> Result<BatchExternalResolveRecoveryOutput, &'static str> {
    batch_external_resolve_recovery_inner(&studio, &request.batch_id, request.operator_confirmed)
        .await
}

async fn batch_external_resolve_recovery_inner(
    studio: &Studio,
    batch_id: &str,
    operator_confirmed: bool,
) -> Result<BatchExternalResolveRecoveryOutput, &'static str> {
    if !operator_confirmed {
        return Err("Explicit operator batch recovery confirmation is required.");
    }
    validate_build_identifier(batch_id)?;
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
        return Err("Restricted workspaces cannot resolve batch recovery.");
    }
    let Some((_grant_id, _grant)) = studio
        .store
        .active_grant_with_id(
            BROKER_ACTOR,
            WORKSPACE,
            Scope::ExecuteRuntime,
            SystemTime::now(),
        )
        .await
        .map_err(|_| "Execution authorization unavailable.")?
    else {
        return Err("A live, unexpired execute_runtime grant is required.");
    };
    {
        let state = studio.execution_state.lock().await;
        if state.cancel_tokens.contains_key(batch_id) {
            return Err("Cannot resolve recovery while the batch is still active.");
        }
    }

    let row = studio
        .store
        .get_batch_run(batch_id, WORKSPACE, BROKER_ACTOR)
        .await
        .map_err(|_| "External batch run record unavailable.")?
        .ok_or("External batch run record not found.")?;
    if row.workspace_id != WORKSPACE || row.actor != BROKER_ACTOR {
        return Err("External batch run does not belong to the active workspace or actor.");
    }
    if !row.recovery_required {
        return Err("External batch run is not awaiting recovery.");
    }

    // Zero-item refusal: a batch in recovery always carries at least one linked
    // item (creation enforces 1..=256); an empty recovery row carries no
    // reconcilable evidence.
    let items = studio
        .store
        .list_batch_items(batch_id)
        .await
        .map_err(|_| "External batch items are unavailable.")?;
    if items.is_empty() {
        return Err("Cannot resolve batch recovery without linked batch items.");
    }

    let now = now_unix_ms();
    let evidence = VerifiedBatchRecoveryEvidence::from_reconciled_batch(
        batch_id.to_string(),
        WORKSPACE.to_string(),
        now,
        true,
    )
    .map_err(|_| "Batch recovery evidence construction failed.")?;

    studio
        .store
        .resolve_external_batch_recovery(batch_id, WORKSPACE, BROKER_ACTOR, &evidence, now)
        .await
        .map_err(|_| "Could not persist batch recovery resolution.")?;

    Ok(BatchExternalResolveRecoveryOutput {
        batch_id: batch_id.to_string(),
        resolved: true,
        historical_lifecycle: row.lifecycle.clone(),
        halted_on_unknown: row.halted_on_unknown,
        evidence_digest: evidence.evidence_digest().to_string(),
        resolved_at: now,
    })
}

// The module is crate-visible so `build_commands` tests can reuse the owner-helper
// readiness helpers instead of divergent copies.
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use macrovix_platform_core::CapabilityRegistry;
    use macrovix_protocol::CreateProjectRequest;
    use macrovix_protocol::execution::BatchItemRequest;
    use macrovix_workbench::{ProjectService, WorkbenchStore};
    use std::collections::HashMap;
    use std::sync::atomic::AtomicU64;
    use std::time::Duration;
    use tokio::sync::Mutex;

    pub(crate) async fn disposable_studio(tag: &str) -> (Studio, std::path::PathBuf, String) {
        let mut dir = std::env::temp_dir();
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // Process id + nanosecond timestamp: unique across concurrently running test binaries.
        dir.push(format!(
            "macrovix_exec_cmd_{tag}_{}_{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = macrovix_database::Store::open(&dir.join("studio.sqlite3"))
            .await
            .unwrap();
        store.ensure_workspace(WORKSPACE, &dir).await.unwrap();

        let proj_dir = dir.join("proj_a");
        std::fs::create_dir_all(&proj_dir).unwrap();
        let svc = ProjectService::new(proj_dir.clone());
        let created = svc
            .create_project(&CreateProjectRequest {
                name: "Proj A".to_string(),
                template: "empty".to_string(),
                source_dir: None,
            })
            .unwrap();
        let proj_id = created.project.project_id.clone();
        WorkbenchStore::new(&store)
            .register_project(WORKSPACE, &proj_id, "Proj A", &created.manifest_path)
            .await
            .unwrap();

        let mut services = HashMap::new();
        services.insert(proj_id.clone(), svc);

        let studio = Studio {
            store,
            data_directory: dir.clone(),
            mock: Mutex::new(None),
            capabilities: Mutex::new(CapabilityRegistry::new()),
            workbench_services: Mutex::new(services),
            gate_log: None,
            gate_sequence: AtomicU64::new(0),
            language_indexes: std::sync::Mutex::new(BTreeMap::new()),
            execution_state: Mutex::new(ExecutionHostState::default()),
        };
        (studio, dir, proj_id)
    }

    /// Fresh disposable directory whose name carries the process id and a nanosecond
    /// timestamp, so concurrently running test binaries cannot collide on it.
    fn disposable_test_dir(name_prefix: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("{name_prefix}_{}_{}", std::process::id(), nanos));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Resources a disposable test owns and that must be released even if the test panics.
    #[derive(Clone, Default)]
    pub(crate) struct TestResources(std::rc::Rc<std::cell::RefCell<ResourceList>>);

    #[derive(Default)]
    struct ResourceList {
        dirs: Vec<PathBuf>,
        pools: Vec<sqlx::SqlitePool>,
    }

    impl TestResources {
        /// Registers a directory for removal when the test ends.
        pub(crate) fn own_dir(&self, dir: PathBuf) {
            self.0.borrow_mut().dirs.push(dir);
        }

        /// Registers a SQLite pool for closure when the test ends. sqlx only closes
        /// connections through `Pool::close().await`; a pool dropped during unwinding leaves
        /// `studio.sqlite3` open for the rest of the process, which keeps its directory
        /// undeletable on Windows.
        pub(crate) fn own_pool(&self, pool: &sqlx::SqlitePool) {
            self.0.borrow_mut().pools.push(pool.clone());
        }
    }

    /// Runs an async test body on a current-thread runtime and releases everything the body
    /// registered even when it panics: pools are closed, directories are removed, and only
    /// then is the panic resumed so the harness still reports the failure.
    pub(crate) fn run_disposable_test<F, Fut>(body: F)
    where
        F: FnOnce(TestResources) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let resources = TestResources::default();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            rt.block_on(body(resources.clone()));
        }));
        let resource_list = std::mem::take(&mut *resources.0.borrow_mut());
        let ResourceList { dirs, pools } = resource_list;
        rt.block_on(async {
            for pool in &pools {
                pool.close().await;
            }
        });
        for dir in &dirs {
            let _ = std::fs::remove_dir_all(dir);
        }
        if let Err(payload) = outcome {
            std::panic::resume_unwind(payload);
        }
    }

    /// Readiness budget for `worker_owner_helper.exe`. The unoptimized test-profile helper
    /// must verify the pinned executable hash before it can spawn its worker, which costs
    /// ~8.3 s of CPU for the 100 MB `node.exe`. Measured publication latency: 8.2-11.4 s on
    /// an idle host, ~10 s inside the concurrent Studio suite, 29.6 s with the helper sharing
    /// one core with two busy threads and 55.3 s with five. The previous 15 s budget left
    /// under 1.8x headroom and expired under concurrent regression load. 90 s keeps >= 1.6x
    /// headroom over the harshest observed contention (>= 7.9x over the idle worst case)
    /// while still bounding a hung helper; the wait ends as soon as readiness is published.
    pub(crate) const OWNER_HELPER_READY_TIMEOUT: Duration = Duration::from_secs(90);

    /// Owner helper process owned by a test. Dropping it without an explicit wait kills
    /// the helper, so a failed assertion can never leak it or, through Job Object
    /// `KILL_ON_JOB_CLOSE`, its worker and descendant processes.
    pub(crate) struct OwnerHelperChild(pub(crate) std::process::Child);

    impl std::ops::Deref for OwnerHelperChild {
        type Target = std::process::Child;

        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }

    impl std::ops::DerefMut for OwnerHelperChild {
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.0
        }
    }

    impl Drop for OwnerHelperChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Spawns a test-only owner helper with captured stdio so that a premature exit can be
    /// reported together with its exit code, stdout and stderr.
    pub(crate) fn spawn_owner_helper(helper_exe: &Path, args: &[&Path]) -> OwnerHelperChild {
        let mut command = std::process::Command::new(helper_exe);
        for arg in args {
            command.arg(arg);
        }
        OwnerHelperChild(
            command
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .expect("spawn owner helper"),
        )
    }

    enum ReadyFile {
        Absent,
        Incomplete,
        Published(serde_json::Value),
    }

    /// Reads a readiness file without ever accepting a partial publication. Helpers publish
    /// by atomic rename; anything that exists but is not yet a complete JSON object (or is
    /// transiently unreadable) is treated as not ready.
    fn read_ready_file(ready_file: &Path) -> ReadyFile {
        let Ok(text) = std::fs::read_to_string(ready_file) else {
            return ReadyFile::Absent;
        };
        match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(value) if value.is_object() => ReadyFile::Published(value),
            _ => ReadyFile::Incomplete,
        }
    }

    /// Drains the helper's captured stdout/stderr. Only called once the helper has exited
    /// and its worker tree has been reaped, so every write end of both pipes is closed.
    pub(crate) fn owner_helper_output(child: &mut OwnerHelperChild) -> (String, String) {
        const CAP: u64 = 8_192;
        let mut stdout = String::new();
        let mut stderr = String::new();
        if let Some(mut pipe) = child.stdout.take() {
            let mut capped: Box<dyn std::io::Read> = Box::new(std::io::Read::take(&mut pipe, CAP));
            let _ = capped.read_to_string(&mut stdout);
        }
        if let Some(mut pipe) = child.stderr.take() {
            let mut capped: Box<dyn std::io::Read> = Box::new(std::io::Read::take(&mut pipe, CAP));
            let _ = capped.read_to_string(&mut stderr);
        }
        (stdout, stderr)
    }

    /// Bounded readiness wait for a test-owned owner helper.
    ///
    /// Never reads the readiness file unconditionally: a premature helper exit is reported
    /// with its exit code and captured output, an incomplete publication (helpers publish
    /// by atomic rename) is tolerated until the deadline, and an expired deadline terminates
    /// the helper and reports its exit state, output and the elapsed startup time. The
    /// helper is always reaped before an error is returned, so nothing outlives the test.
    pub(crate) async fn try_await_owner_helper_ready(
        helper: &mut OwnerHelperChild,
        ready_file: &Path,
        timeout: Duration,
    ) -> Result<(serde_json::Value, Duration), String> {
        let started = std::time::Instant::now();
        let mut incomplete_read = false;
        loop {
            if let Some(status) = helper.try_wait().expect("poll owner helper") {
                let (stdout, stderr) = owner_helper_output(helper);
                return Err(format!(
                    "owner helper exited before publishing readiness after {:?}: {status}; \
                     ready_file_present={}; stdout={stdout:?}; stderr={stderr:?}",
                    started.elapsed(),
                    ready_file.exists()
                ));
            }
            match read_ready_file(ready_file) {
                ReadyFile::Published(value) => return Ok((value, started.elapsed())),
                ReadyFile::Incomplete => incomplete_read = true,
                ReadyFile::Absent => {}
            }
            if started.elapsed() >= timeout {
                let _ = helper.kill();
                let status = helper.wait();
                let (stdout, stderr) = owner_helper_output(helper);
                return Err(format!(
                    "owner helper did not publish readiness within {timeout:?} (elapsed {:?}); \
                     it was still running and has been terminated: {status:?}; \
                     ready_file_present={}; incomplete_read={incomplete_read}; \
                     stdout={stdout:?}; stderr={stderr:?}",
                    started.elapsed(),
                    ready_file.exists()
                ));
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// [`try_await_owner_helper_ready`], failing the test with the readiness diagnostic.
    pub(crate) async fn await_owner_helper_ready(
        helper: &mut OwnerHelperChild,
        ready_file: &Path,
        timeout: Duration,
    ) -> (serde_json::Value, Duration) {
        try_await_owner_helper_ready(helper, ready_file, timeout)
            .await
            .unwrap_or_else(|diagnostic| panic!("{diagnostic}"))
    }

    /// Resolves the test-only `worker_owner_helper.exe` next to this crate's examples.
    fn worker_owner_helper_exe() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join(r"target\debug\examples\worker_owner_helper.exe")
    }

    #[test]
    fn readiness_file_reader_rejects_partial_publication() {
        run_disposable_test(|res| async move {
            let dir = disposable_test_dir("macrovix_exec_cmd_ready_partial");
            res.own_dir(dir.clone());
            let ready_file = dir.join("ready.json");
            assert!(matches!(read_ready_file(&ready_file), ReadyFile::Absent));
            std::fs::write(&ready_file, "").unwrap();
            assert!(matches!(
                read_ready_file(&ready_file),
                ReadyFile::Incomplete
            ));
            std::fs::write(&ready_file, "{\"helperPid\":12").unwrap();
            assert!(matches!(
                read_ready_file(&ready_file),
                ReadyFile::Incomplete
            ));
            std::fs::write(&ready_file, "[1,2]").unwrap();
            assert!(matches!(
                read_ready_file(&ready_file),
                ReadyFile::Incomplete
            ));
            std::fs::write(&ready_file, "{\"helperPid\":12}").unwrap();
            assert!(matches!(
                read_ready_file(&ready_file),
                ReadyFile::Published(_)
            ));
        });
    }

    #[test]
    fn owner_helper_premature_exit_is_reported_with_code_and_output() {
        use macrovix_execution_manager::external_worker::is_process_alive;

        run_disposable_test(|res| async move {
            let dir = disposable_test_dir("macrovix_exec_cmd_ready_exit");
            res.own_dir(dir.clone());
            let ready_file = dir.join("ready.json");
            let helper_exe = worker_owner_helper_exe();
            assert!(helper_exe.exists());
            // An unsupported runtime makes the helper fail long before it publishes readiness.
            let mut helper = spawn_owner_helper(
                &helper_exe,
                &[Path::new("unsupported"), &dir, &dir, &ready_file, &dir],
            );
            let diagnostic =
                try_await_owner_helper_ready(&mut helper, &ready_file, OWNER_HELPER_READY_TIMEOUT)
                    .await
                    .unwrap_err();
            assert!(
                diagnostic.contains("exited before publishing readiness"),
                "{diagnostic}"
            );
            assert!(diagnostic.contains("exit code: 101"), "{diagnostic}");
            assert!(
                diagnostic.contains("unsupported runtime: unsupported"),
                "{diagnostic}"
            );
            assert!(!ready_file.exists());
            assert!(!is_process_alive(helper.id()));
        });
    }

    #[test]
    fn owner_helper_deadline_expiry_terminates_helper_and_reports_elapsed() {
        use macrovix_execution_manager::external_worker::is_process_alive;

        run_disposable_test(|res| async move {
            let dir = disposable_test_dir("macrovix_exec_cmd_ready_deadline");
            res.own_dir(dir.clone());
            let ready_file = dir.join("ready.json");
            let helper_exe = worker_owner_helper_exe();
            let node_mjs = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join(r"tools\workers\synthetic-node-worker.mjs");
            assert!(helper_exe.exists() && node_mjs.exists());
            let mut helper = spawn_owner_helper(
                &helper_exe,
                &[
                    Path::new("javascript"),
                    &node_mjs,
                    &dir,
                    &ready_file,
                    &dir.join("late.txt"),
                ],
            );
            // The helper cannot verify the 100 MB node.exe and publish within this budget.
            let diagnostic =
                try_await_owner_helper_ready(&mut helper, &ready_file, Duration::from_millis(200))
                    .await
                    .unwrap_err();
            assert!(
                diagnostic.contains("did not publish readiness within 200ms"),
                "{diagnostic}"
            );
            assert!(diagnostic.contains("has been terminated"), "{diagnostic}");
            assert!(!ready_file.exists());
            assert!(
                !is_process_alive(helper.id()),
                "an expired deadline must reap the helper"
            );
        });
    }

    #[test]
    fn disposable_test_runner_releases_resources_when_the_body_panics() {
        let observed_dir = std::rc::Rc::new(std::cell::RefCell::new(None::<PathBuf>));
        let outcome = {
            let observed_dir = observed_dir.clone();
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_disposable_test(move |res| {
                    let observed_dir = observed_dir.clone();
                    async move {
                        let dir = disposable_test_dir("macrovix_exec_cmd_runner_panics");
                        res.own_dir(dir.clone());
                        *observed_dir.borrow_mut() = Some(dir.clone());
                        let store = macrovix_database::Store::open(&dir.join("studio.sqlite3"))
                            .await
                            .unwrap();
                        res.own_pool(store.pool_handle());
                        panic!("disposable test body failure");
                    }
                })
            }))
        };
        let payload = outcome.expect_err("the runner must resume the body's panic");
        assert_eq!(
            payload.downcast_ref::<&str>(),
            Some(&"disposable test body failure")
        );
        let dir = observed_dir.borrow().clone().expect("body ran");
        assert!(
            !dir.exists(),
            "directory must be removed after a panicking body: {}",
            dir.display()
        );
    }

    /// Required non-zero process id from a readiness payload.
    fn ready_pid(ready: &serde_json::Value, field: &str) -> u32 {
        ready[field]
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .filter(|pid| *pid > 0)
            .unwrap_or_else(|| panic!("readiness JSON lacks a valid '{field}': {ready}"))
    }

    #[test]
    fn stage_a_enforces_trust_execute_mock_grant_runtime_gate_and_persistence() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (studio, dir, proj_id) = disposable_studio("auth").await;
            let req = StageAExecutionRunInput {
                request: ExecutionRequest {
                    schema_version: 1,
                    execution_id: "stage_a_1".into(),
                    project_id: proj_id.clone(),
                    session_id: "sess_1".into(),
                    runtime: "mock".into(),
                    entry_point: "Main.Run".into(),
                    timeout_ms: 5_000,
                    permission_profile_id: "prof_mock".into(),
                    arguments_summary: "{}".into(),
                },
                operator_confirmed: true,
                consent_id: None,
                approved_preview_id: None,
                approved_preview_digest: None,
                approved_preview_expires_at_epoch_ms: None,
            };

            // Restricted workspace refused
            assert!(execution_run_inner(&studio, req.clone()).await.is_err());

            // Trusted workspace with only WorkbenchWrite (not ExecuteMock) refused
            studio
                .store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();
            let future = SystemTime::now() + Duration::from_secs(600);
            studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::WorkbenchWrite, future)
                .await
                .unwrap();
            assert!(execution_run_inner(&studio, req.clone()).await.is_err());

            // Issue ExecuteMock grant -> succeeds and persists
            studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteMock, future)
                .await
                .unwrap();
            let ok = execution_run_inner(&studio, req.clone()).await.unwrap();
            assert_eq!(ok.rpc_outcome, "SUCCEEDED");

            // External and native runtimes refused
            for bad_rt in ["dotnet", "python", "javascript", "native"] {
                let mut bad = req.clone();
                bad.request.execution_id = format!("bad_{bad_rt}");
                bad.request.runtime = bad_rt.to_string();
                assert!(execution_run_inner(&studio, bad).await.is_err());
            }

            // Status reflects persisted run
            let status = execution_status_inner(
                &studio,
                StageAExecutionStatusInput {
                    project_id: proj_id.clone(),
                    preview_request: None,
                },
            )
            .await
            .unwrap();
            assert_eq!(status.recent_runs.len(), 1);

            // Debug lifecycle + setBreakpoints + VBA unsupported
            let dbg = debug_session_start_inner(
                &studio,
                DebugSessionStartRequest {
                    session_id: "dbg_stage_a".into(),
                    project_id: proj_id.clone(),
                    runtime: "mock".into(),
                    entry_point: "Main.Run".into(),
                    breakpoints: vec![],
                },
            )
            .await
            .unwrap();
            assert_eq!(dbg.state, "paused");

            let bps = debug_session_step_inner(
                &studio,
                StageADebugStepInput {
                    step: DebugStepRequest {
                        session_id: "dbg_stage_a".into(),
                        action: "setBreakpoints".into(),
                        frame_id: 1,
                    },
                    project_id: proj_id.clone(),
                    breakpoints: Some(vec![BreakpointSpec {
                        id: "bp_1".into(),
                        source_path: "src/Main.bas".into(),
                        line: 12,
                        verified: true,
                    }]),
                },
            )
            .await
            .unwrap();
            assert_eq!(bps.variables[1].value_preview, "1");

            // Batch run persists
            let batch = batch_run_inner(
                &studio,
                StageABatchRunInput {
                    request: BatchRunRequest {
                        batch_id: "batch_stage_a".into(),
                        project_id: proj_id.clone(),
                        runtime: "mock".into(),
                        collision_policy: "fail".into(),
                        items: vec![BatchItemRequest {
                            item_id: "item_1".into(),
                            source_path: "src/Main.bas".into(),
                            output_path: "dist/out.txt".into(),
                        }],
                    },
                    existing_outputs: vec![],
                    operator_confirmed: true,
                },
            )
            .await
            .unwrap();
            assert_eq!(batch.completed_count, 1);

            // Revoke ExecuteMock -> immediate refusal
            studio
                .store
                .revoke_grants(BROKER_ACTOR, WORKSPACE, Scope::ExecuteMock)
                .await
                .unwrap();
            let mut revoked_req = req;
            revoked_req.request.execution_id = "stage_a_revoked".into();
            assert!(execution_run_inner(&studio, revoked_req).await.is_err());

            drop(studio);
            let _ = std::fs::remove_dir_all(dir);
        });
    }

    #[test]
    fn integrated_durable_worker_recovery_blocks_and_reconciles_with_witness() {
        use macrovix_execution_manager::external_worker::{is_process_alive, sha256_hex_bytes};
        use std::path::Path;

        run_disposable_test(|res| async move {
            let (studio, dir, proj_id) = disposable_studio("durable_recovery").await;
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
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteMock, future)
                .await
                .unwrap();

            // 1. Persist durable dispatch intent before launching contained worker
            let exec_id = "durable_abrupt_exec_1";
            studio
                .store
                .create_execution_run(&NewExecutionRun {
                    execution_id: exec_id,
                    workspace_id: WORKSPACE,
                    project_id: &proj_id,
                    actor: BROKER_ACTOR,
                    runtime: "mock",
                    session_id: "sess_durable",
                    generation: 1,
                    grant_id,
                    grant_scope: "execute_mock",
                    context_id: "ctx_durable",
                    created_at: 1000,
                })
                .await
                .unwrap();
            studio
                .store
                .record_dispatch_intent(exec_id, 1, 1005)
                .await
                .unwrap();

            // 2. Launch independent owner helper holding .NET worker + PING descendant
            let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .parent()
                .unwrap();
            let helper_exe = repo_root.join(r"target\debug\examples\worker_owner_helper.exe");
            let dotnet_dll = repo_root.join(
                r"native\src\MacroVix.SyntheticWorker\bin\Debug\net10.0\MacroVix.SyntheticWorker.dll",
            );
            assert!(helper_exe.exists() && dotnet_dll.exists());

            let work_dir = dir.join("worker_work");
            std::fs::create_dir_all(&work_dir).unwrap();
            let ready_file = work_dir.join("ready.json");
            let late_target = work_dir.join("late.txt");

            let mut helper = spawn_owner_helper(
                &helper_exe,
                &[
                    Path::new("dotnet"),
                    &dotnet_dll,
                    &work_dir,
                    &ready_file,
                    &late_target,
                ],
            );
            let (ready, startup_elapsed) =
                await_owner_helper_ready(&mut helper, &ready_file, OWNER_HELPER_READY_TIMEOUT)
                    .await;
            assert_eq!(
                ready_pid(&ready, "helperPid"),
                helper.id(),
                "readiness must be published by the owner helper this test spawned"
            );
            let worker_pid = ready_pid(&ready, "workerPid");
            let descendant_pid = ready_pid(&ready, "descendantPid");
            assert!(is_process_alive(worker_pid) && is_process_alive(descendant_pid));
            eprintln!(
                "[durable-recovery dotnet] owner helper ready after {startup_elapsed:?} \
                 (helper={} worker={worker_pid} descendant={descendant_pid})",
                helper.id()
            );

            // 3. Abruptly kill owner helper and verify worker + descendant termination
            helper.kill().unwrap();
            let _ = helper.wait();
            let kill_deadline = std::time::Instant::now() + Duration::from_secs(3);
            while (is_process_alive(worker_pid) || is_process_alive(descendant_pid))
                && std::time::Instant::now() < kill_deadline
            {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            assert!(!is_process_alive(worker_pid) && !is_process_alive(descendant_pid));

            // 4. Simulate Studio restart: re-open Store and run startup reconciliation
            let db_path = dir.join("studio.sqlite3");
            drop(studio);
            let restarted_store = macrovix_database::Store::open(&db_path).await.unwrap();
            res.own_pool(restarted_store.pool_handle());
            let reconciled = restarted_store
                .reconcile_interrupted_runs_on_startup(2000)
                .await
                .unwrap();
            assert_eq!(reconciled, 1);

            let unresolved = restarted_store
                .unresolved_recovery_runs(WORKSPACE)
                .await
                .unwrap();
            assert_eq!(unresolved.len(), 1);
            assert_eq!(unresolved[0].execution_id, exec_id);
            assert_eq!(unresolved[0].rpc_outcome, "UNKNOWN");

            // 5. Fabricated / invalid recovery evidence refused
            assert!(
                restarted_store
                    .record_recovery_resolution(
                        exec_id,
                        WORKSPACE,
                        BROKER_ACTOR,
                        "",
                        &"a".repeat(64),
                        2100
                    )
                    .await
                    .is_err()
            );
            assert!(
                restarted_store
                    .record_recovery_resolution(
                        exec_id,
                        WORKSPACE,
                        BROKER_ACTOR,
                        "witness",
                        "short",
                        2100
                    )
                    .await
                    .is_err()
            );

            // 6. Duplicate dispatch / replay refused, and new execution blocked until resolved
            let witness_digest = sha256_hex_bytes(
                format!("worker_pid={worker_pid};descendant_pid={descendant_pid};alive=false")
                    .as_bytes(),
            );
            restarted_store
                .record_recovery_resolution(
                    exec_id,
                    WORKSPACE,
                    BROKER_ACTOR,
                    "job-object-termination-witness-v1",
                    &witness_digest,
                    2200,
                )
                .await
                .unwrap();
            assert!(
                restarted_store
                    .unresolved_recovery_runs(WORKSPACE)
                    .await
                    .unwrap()
                    .is_empty()
            );

            restarted_store.close().await;
        });
    }

    #[test]
    fn integrated_nodejs_durable_worker_recovery_and_fabricated_evidence_rejection() {
        use macrovix_execution_manager::external_worker::RetainedProcessHandle;
        use std::path::Path;

        run_disposable_test(|res| async move {
            let (studio, dir, proj_id) = disposable_studio("nodejs_durable_recovery").await;
            res.own_dir(dir.clone());
            res.own_pool(studio.store.pool_handle());
            studio
                .store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();
            let future = SystemTime::now() + std::time::Duration::from_secs(600);
            let grant_id = studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteMock, future)
                .await
                .unwrap();

            // 1. Persist durable dispatch intent before launching Node.js worker
            let exec_id = "durable_nodejs_abrupt_1";
            studio
                .store
                .create_execution_run(&NewExecutionRun {
                    execution_id: exec_id,
                    workspace_id: WORKSPACE,
                    project_id: &proj_id,
                    actor: BROKER_ACTOR,
                    runtime: "mock",
                    session_id: "sess_node",
                    generation: 1,
                    grant_id,
                    grant_scope: "execute_mock",
                    context_id: "ctx_node",
                    created_at: 1000,
                })
                .await
                .unwrap();
            studio
                .store
                .record_dispatch_intent(exec_id, 1, 1005)
                .await
                .unwrap();

            // 2. Launch independent owner helper holding Node.js worker + PING descendant
            let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .parent()
                .unwrap();
            let helper_exe = repo_root.join(r"target\debug\examples\worker_owner_helper.exe");
            let node_mjs = repo_root.join(r"tools\workers\synthetic-node-worker.mjs");
            assert!(helper_exe.exists() && node_mjs.exists());

            let work_dir = dir.join("node_work");
            std::fs::create_dir_all(&work_dir).unwrap();
            let ready_file = work_dir.join("ready.json");
            let late_target = work_dir.join("late_node.txt");

            let mut helper = spawn_owner_helper(
                &helper_exe,
                &[
                    Path::new("javascript"),
                    &node_mjs,
                    &work_dir,
                    &ready_file,
                    &late_target,
                ],
            );
            let (ready, startup_elapsed) =
                await_owner_helper_ready(&mut helper, &ready_file, OWNER_HELPER_READY_TIMEOUT)
                    .await;
            assert_eq!(
                ready_pid(&ready, "helperPid"),
                helper.id(),
                "readiness must be published by the owner helper this test spawned"
            );
            let worker_pid = ready_pid(&ready, "workerPid");
            let descendant_pid = ready_pid(&ready, "descendantPid");
            eprintln!(
                "[nodejs-durable] owner helper ready after {startup_elapsed:?} \
                 (helper={} worker={worker_pid} descendant={descendant_pid})",
                helper.id()
            );

            // Retain kernel handles before killing owner helper
            let worker_handle = RetainedProcessHandle::retain(worker_pid).unwrap();
            let descendant_handle = RetainedProcessHandle::retain(descendant_pid).unwrap();
            let worker_ctime = worker_handle.creation_time_100ns;
            let desc_ctime = descendant_handle.creation_time_100ns;

            // 3. Abruptly kill owner helper and wait on retained handles
            helper.kill().unwrap();
            let _ = helper.wait();
            let worker_exit = worker_handle
                .wait_signalled(std::time::Duration::from_secs(3))
                .expect("Node.js worker handle signalled");
            let desc_exit = descendant_handle
                .wait_signalled(std::time::Duration::from_secs(3))
                .expect("Node.js descendant handle signalled");

            // 4. Restart reconciliation preserves UNKNOWN & blocks replay
            let db_path = dir.join("studio.sqlite3");
            drop(studio);
            let restarted = macrovix_database::Store::open(&db_path).await.unwrap();
            res.own_pool(restarted.pool_handle());
            assert_eq!(
                restarted
                    .reconcile_interrupted_runs_on_startup(2000)
                    .await
                    .unwrap(),
                1
            );
            assert_eq!(
                restarted
                    .unresolved_recovery_runs(WORKSPACE)
                    .await
                    .unwrap()
                    .len(),
                1
            );

            // Duplicate execution_id refused
            assert!(
                restarted
                    .create_execution_run(&NewExecutionRun {
                        execution_id: exec_id,
                        workspace_id: WORKSPACE,
                        project_id: &proj_id,
                        actor: BROKER_ACTOR,
                        runtime: "mock",
                        session_id: "sess_node",
                        generation: 1,
                        grant_id,
                        grant_scope: "execute_mock",
                        context_id: "ctx_node",
                        created_at: 2010,
                    })
                    .await
                    .is_err()
            );

            // 5. Unverified witness (STILL_ACTIVE=259 or zero PID) MUST be rejected
            assert!(
                macrovix_database::execution::VerifiedProcessTermination::from_signalled_exits(
                    worker_pid,
                    worker_ctime,
                    259, // STILL_ACTIVE
                    descendant_pid,
                    desc_ctime,
                    desc_exit,
                )
                .is_err()
            );

            // 6. Trusted backend-minted RecoveryWitnessToken clears unresolved gate while preserving UNKNOWN row
            let term =
                macrovix_database::execution::VerifiedProcessTermination::from_signalled_exits(
                    worker_pid,
                    worker_ctime,
                    worker_exit,
                    descendant_pid,
                    desc_ctime,
                    desc_exit,
                )
                .unwrap();
            let token = macrovix_database::execution::RecoveryWitnessToken::from_backend_witness(
                exec_id,
                "job-object-retained-handle-witness-v1",
                &term,
            )
            .unwrap();
            restarted
                .record_verified_recovery_resolution(WORKSPACE, BROKER_ACTOR, &token, 2200)
                .await
                .unwrap();
            assert!(
                restarted
                    .unresolved_recovery_runs(WORKSPACE)
                    .await
                    .unwrap()
                    .is_empty()
            );
            let runs = restarted
                .list_execution_runs(WORKSPACE, BROKER_ACTOR, 10)
                .await
                .unwrap();
            assert_eq!(runs[0].rpc_outcome, "UNKNOWN");

            restarted.close().await;
        });
    }

    #[test]
    fn authoritative_preview_enforces_identity_expiry_and_execute_runtime_scope() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (studio, dir, proj_id) = disposable_studio("auth_preview").await;
            studio
                .store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();
            let future = SystemTime::now() + Duration::from_secs(600);
            // ExecuteMock alone must NOT allow external preview or external execution
            studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteMock, future)
                .await
                .unwrap();

            let base_req = ExecutionRequest {
                schema_version: 1,
                execution_id: "prev_test_1".into(),
                project_id: proj_id.clone(),
                session_id: "sess_prev".into(),
                runtime: "javascript".into(),
                entry_point: "identify".into(),
                timeout_ms: 5_000,
                permission_profile_id: "prof_prev".into(),
                arguments_summary: "{}".into(),
            };
            assert!(
                execution_status_inner(
                    &studio,
                    StageAExecutionStatusInput {
                        project_id: proj_id.clone(),
                        preview_request: Some(base_req.clone()),
                    },
                )
                .await
                .is_err(),
                "ExecuteMock must not authorize external preview"
            );

            // Issue ExecuteRuntime -> preview succeeds
            studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteRuntime, future)
                .await
                .unwrap();
            let status = execution_status_inner(
                &studio,
                StageAExecutionStatusInput {
                    project_id: proj_id.clone(),
                    preview_request: Some(base_req.clone()),
                },
            )
            .await
            .unwrap();
            let preview = status.preview.expect("preview should be returned");
            assert_eq!(preview.actor, BROKER_ACTOR);
            assert_eq!(preview.workspace_id, WORKSPACE);
            assert_eq!(preview.project_id, proj_id);
            assert_eq!(preview.runtime, "nodejs");
            assert!(preview.preview_id.starts_with("prev_"));

            // 1. Missing preview id/digest rejected (zero worker launch)
            let no_preview = StageAExecutionRunInput {
                request: base_req.clone(),
                operator_confirmed: true,
                consent_id: None,
                approved_preview_id: None,
                approved_preview_digest: None,
                approved_preview_expires_at_epoch_ms: None,
            };
            assert!(execution_run_inner(&studio, no_preview).await.is_err());

            // 2. Fabricated preview id/digest rejected even with future caller-supplied expiry
            let mut fab_preview = preview.clone();
            fab_preview.preview_id = "prev_fabricated_0000".into();
            fab_preview.preview_digest = compute_authoritative_preview_digest(&fab_preview);
            assert!(
                execution_run_inner(
                    &studio,
                    StageAExecutionRunInput {
                        request: base_req.clone(),
                        operator_confirmed: true,
                        consent_id: None,
                        approved_preview_id: Some(fab_preview.preview_id),
                        approved_preview_digest: Some(fab_preview.preview_digest),
                        approved_preview_expires_at_epoch_ms: Some(i64::MAX),
                    },
                )
                .await
                .is_err(),
                "fabricated preview id/digest must be rejected"
            );

            // 3. Stale / changed argument rejected
            let mut changed_args = base_req.clone();
            changed_args.arguments_summary = "{\"tamper\":1}".into();
            assert!(
                execution_run_inner(
                    &studio,
                    StageAExecutionRunInput {
                        request: changed_args,
                        operator_confirmed: true,
                        consent_id: None,
                        approved_preview_id: Some(preview.preview_id.clone()),
                        approved_preview_digest: Some(preview.preview_digest.clone()),
                        approved_preview_expires_at_epoch_ms: Some(
                            preview.consent_expires_at_epoch_ms
                        ),
                    },
                )
                .await
                .is_err()
            );

            // 4. Re-issuing preview and forcing backend expiry -> caller-supplied future expiry CANNOT bypass backend expiry!
            let status2 = execution_status_inner(
                &studio,
                StageAExecutionStatusInput {
                    project_id: proj_id.clone(),
                    preview_request: Some(base_req.clone()),
                },
            )
            .await
            .unwrap();
            let p_exp = status2.preview.unwrap();
            {
                let mut st = studio.execution_state.lock().await;
                st.issued_previews
                    .get_mut(&p_exp.preview_id)
                    .unwrap()
                    .consent_expires_at_epoch_ms = 1;
            }
            assert!(
                execution_run_inner(
                    &studio,
                    StageAExecutionRunInput {
                        request: base_req.clone(),
                        operator_confirmed: true,
                        consent_id: None,
                        approved_preview_id: Some(p_exp.preview_id),
                        approved_preview_digest: Some(p_exp.preview_digest),
                        approved_preview_expires_at_epoch_ms: Some(i64::MAX),
                    },
                )
                .await
                .is_err(),
                "caller-supplied expiry must never override expired backend preview"
            );

            // 5. Cross-project reuse rejected
            let status3 = execution_status_inner(
                &studio,
                StageAExecutionStatusInput {
                    project_id: proj_id.clone(),
                    preview_request: Some(base_req.clone()),
                },
            )
            .await
            .unwrap();
            let p_cross = status3.preview.unwrap();
            let mut other_proj_req = base_req.clone();
            other_proj_req.project_id = "other_proj".into();
            assert!(
                execution_run_inner(
                    &studio,
                    StageAExecutionRunInput {
                        request: other_proj_req,
                        operator_confirmed: true,
                        consent_id: None,
                        approved_preview_id: Some(p_cross.preview_id),
                        approved_preview_digest: Some(p_cross.preview_digest),
                        approved_preview_expires_at_epoch_ms: None,
                    },
                )
                .await
                .is_err()
            );

            // Confirm zero runs were persisted on denials
            let runs = studio
                .store
                .list_execution_runs(WORKSPACE, BROKER_ACTOR, 10)
                .await
                .unwrap();
            assert!(
                runs.is_empty(),
                "denied previews must never launch or persist runs"
            );
            assert_eq!(
                studio
                    .execution_state
                    .lock()
                    .await
                    .external_worker_spawn_attempts
                    .load(Ordering::Acquire),
                0,
                "denied previews must record zero backend spawn attempts"
            );

            // 6. Concurrent approval of the same backend preview -> exactly 1 wins, 1 refused; replay refused
            let status4 = execution_status_inner(
                &studio,
                StageAExecutionStatusInput {
                    project_id: proj_id.clone(),
                    preview_request: Some(base_req.clone()),
                },
            )
            .await
            .unwrap();
            let p_conc = status4.preview.unwrap();
            let run_input_a = StageAExecutionRunInput {
                request: base_req.clone(),
                operator_confirmed: true,
                consent_id: None,
                approved_preview_id: Some(p_conc.preview_id.clone()),
                approved_preview_digest: Some(p_conc.preview_digest.clone()),
                approved_preview_expires_at_epoch_ms: None,
            };
            let run_input_b = run_input_a.clone();
            let (res_a, res_b) = tokio::join!(
                execution_run_inner(&studio, run_input_a),
                execution_run_inner(&studio, run_input_b)
            );
            let ok_count = usize::from(res_a.is_ok()) + usize::from(res_b.is_ok());
            assert_eq!(
                ok_count, 1,
                "concurrent approval of one preview must allow only 1 winner"
            );

            // Replay of the consumed preview_id must fail
            assert!(
                execution_run_inner(
                    &studio,
                    StageAExecutionRunInput {
                        request: base_req,
                        operator_confirmed: true,
                        consent_id: None,
                        approved_preview_id: Some(p_conc.preview_id),
                        approved_preview_digest: Some(p_conc.preview_digest),
                        approved_preview_expires_at_epoch_ms: None,
                    },
                )
                .await
                .is_err(),
                "replaying consumed preview_id must be refused"
            );

            drop(studio);
            let _ = std::fs::remove_dir_all(dir);
        });
    }

    #[test]
    fn stage_c_workspace_nodejs_executes_closure_and_rejects_unsupported_deps() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (studio, dir, proj_id) = disposable_studio("stagec_ws_node").await;
            let project_root = {
                let services = studio.workbench_services.lock().await;
                services.get(&proj_id).unwrap().workspace_root().to_path_buf()
            };
            std::fs::create_dir_all(project_root.join("src")).unwrap();
            std::fs::write(
                project_root.join("src/helper.mjs"),
                b"export function fmt(x) { return `ws:${x}`; }\n",
            )
            .unwrap();
            std::fs::write(
                project_root.join("src/main.mjs"),
                b"import { fmt } from './helper.mjs';\nconsole.log(fmt(process.argv[2] ?? 'none'));\nconsole.error('err-line token=secret123');\n",
            )
            .unwrap();
            std::fs::write(
                project_root.join("src/bad_npm.mjs"),
                b"import _ from 'lodash';\n",
            )
            .unwrap();

            studio
                .store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();
            let future = SystemTime::now() + Duration::from_secs(600);
            studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteRuntime, future)
                .await
                .unwrap();

            // Unsupported bare npm dependency rejected at preview
            assert!(
                execution_status_inner(
                    &studio,
                    StageAExecutionStatusInput {
                        project_id: proj_id.clone(),
                        preview_request: Some(ExecutionRequest {
                            schema_version: 1,
                            execution_id: "sc_bad_dep".into(),
                            project_id: proj_id.clone(),
                            session_id: "sess_sc".into(),
                            runtime: "javascript".into(),
                            entry_point: "src/bad_npm.mjs".into(),
                            timeout_ms: 5_000,
                            permission_profile_id: "prof_sc".into(),
                            arguments_summary: "[]".into(),
                        }),
                    },
                )
                .await
                .is_err()
            );

            // Supported local closure preview + execution
            let ws_req = ExecutionRequest {
                schema_version: 1,
                execution_id: "sc_ok_1".into(),
                project_id: proj_id.clone(),
                session_id: "sess_sc".into(),
                runtime: "javascript".into(),
                entry_point: "src/main.mjs".into(),
                timeout_ms: 5_000,
                permission_profile_id: "prof_sc".into(),
                arguments_summary: "[\"alpha\"]".into(),
            };
            let st = execution_status_inner(
                &studio,
                StageAExecutionStatusInput {
                    project_id: proj_id.clone(),
                    preview_request: Some(ws_req.clone()),
                },
            )
            .await
            .unwrap();
            let p = st.preview.unwrap();
            assert_eq!(p.execution_mode, "workspaceNodeJs");
            assert_eq!(p.dependency_paths, vec!["src/helper.mjs".to_string()]);

            let res = execution_run_inner(
                &studio,
                StageAExecutionRunInput {
                    request: ws_req,
                    operator_confirmed: true,
                    consent_id: None,
                    approved_preview_id: Some(p.preview_id),
                    approved_preview_digest: Some(p.preview_digest),
                    approved_preview_expires_at_epoch_ms: None,
                },
            )
            .await
            .unwrap();
            assert_eq!(res.lifecycle, "completed");
            assert_eq!(res.rpc_outcome, "SUCCEEDED");
            assert!(res.logs.iter().any(|l| l.text.contains("ws:alpha")));
            assert!(
                res.logs
                    .iter()
                    .any(|l| l.text.contains("[stderr] err-line") && l.text.contains("[REDACTED]"))
            );

            drop(studio);
            let _ = std::fs::remove_dir_all(dir);
        });
    }

    #[test]
    fn stage_d_dotnet_denials_and_timeout_recovery_zero_spawn() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (studio, dir, proj_id) = disposable_studio("staged_sec_reg").await;
            let project_root = {
                let services = studio.workbench_services.lock().await;
                services
                    .get(&proj_id)
                    .unwrap()
                    .workspace_root()
                    .to_path_buf()
            };
            let prebuilt = project_root.join("prebuilt");
            std::fs::create_dir_all(&prebuilt).unwrap();
            let fixture_bin = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .and_then(|p| p.parent())
                .and_then(|p| p.parent())
                .unwrap()
                .join(r"native\src\MacroVix.SyntheticWorker\bin\Debug\net10.0");
            for fname in [
                "MacroVix.SyntheticWorker.dll",
                "MacroVix.SyntheticWorker.runtimeconfig.json",
                "MacroVix.SyntheticWorker.deps.json",
            ] {
                std::fs::copy(fixture_bin.join(fname), prebuilt.join(fname)).unwrap();
            }

            studio
                .store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();
            let future = SystemTime::now() + Duration::from_secs(600);
            studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteRuntime, future)
                .await
                .unwrap();

            // 1. Dependency modification after preview -> zero spawn attempts
            let req = ExecutionRequest {
                schema_version: 1,
                execution_id: "sd_reg_1".into(),
                project_id: proj_id.clone(),
                session_id: "sess_sd".into(),
                runtime: "dotnet".into(),
                entry_point: "prebuilt/MacroVix.SyntheticWorker.dll".into(),
                timeout_ms: 5_000,
                permission_profile_id: "prof_sd".into(),
                arguments_summary: "[]".into(),
            };
            let prev = execution_status_inner(
                &studio,
                StageAExecutionStatusInput {
                    project_id: proj_id.clone(),
                    preview_request: Some(req.clone()),
                },
            )
            .await
            .unwrap()
            .preview
            .unwrap();

            let deps_file = prebuilt.join("MacroVix.SyntheticWorker.deps.json");
            let orig_deps = std::fs::read(&deps_file).unwrap();
            std::fs::write(&deps_file, [orig_deps.as_slice(), b"\n"].concat()).unwrap();

            assert!(
                execution_run_inner(
                    &studio,
                    StageAExecutionRunInput {
                        request: req.clone(),
                        operator_confirmed: true,
                        consent_id: None,
                        approved_preview_id: Some(prev.preview_id),
                        approved_preview_digest: Some(prev.preview_digest),
                        approved_preview_expires_at_epoch_ms: None,
                    },
                )
                .await
                .is_err()
            );
            assert_eq!(
                studio
                    .execution_state
                    .lock()
                    .await
                    .external_worker_spawn_attempts
                    .load(Ordering::Acquire),
                0,
                "denied Stage D request must record zero spawn attempts"
            );

            // Restore deps and run valid prebuilt .NET execution -> spawn count increments to 1
            std::fs::write(&deps_file, orig_deps).unwrap();
            let prev_ok = execution_status_inner(
                &studio,
                StageAExecutionStatusInput {
                    project_id: proj_id.clone(),
                    preview_request: Some(req.clone()),
                },
            )
            .await
            .unwrap()
            .preview
            .unwrap();
            let ok = execution_run_inner(
                &studio,
                StageAExecutionRunInput {
                    request: req,
                    operator_confirmed: true,
                    consent_id: None,
                    approved_preview_id: Some(prev_ok.preview_id),
                    approved_preview_digest: Some(prev_ok.preview_digest),
                    approved_preview_expires_at_epoch_ms: None,
                },
            )
            .await
            .unwrap();
            assert_eq!(ok.lifecycle, "completed");
            assert_eq!(
                studio
                    .execution_state
                    .lock()
                    .await
                    .external_worker_spawn_attempts
                    .load(Ordering::Acquire),
                1
            );

            drop(studio);
            let _ = std::fs::remove_dir_all(dir);
        });
    }

    #[test]
    fn stage_e_python_workspace_execution_and_zero_spawn_denials() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (studio, dir, proj_id) = disposable_studio("stagee_py").await;
            let project_root = {
                let services = studio.workbench_services.lock().await;
                services
                    .get(&proj_id)
                    .unwrap()
                    .workspace_root()
                    .to_path_buf()
            };
            std::fs::create_dir_all(project_root.join("src")).unwrap();
            std::fs::write(
                project_root.join("src/helper.py"),
                "import math\ndef compute(n):\n    return math.factorial(n)\n",
            )
            .unwrap();
            std::fs::write(
                project_root.join("src/main.py"),
                "import json, sys, helper\nprint(json.dumps({'flags': [sys.flags.ignore_environment, sys.flags.no_user_site, sys.flags.no_site, sys.flags.dont_write_bytecode], 'site': any('site-packages' in p for p in sys.path), 'val': helper.compute(5), 'args': sys.argv[1:]}))\n",
            )
            .unwrap();
            std::fs::write(
                project_root.join("src/bad_import.py"),
                "import requests\nprint('blocked')\n",
            )
            .unwrap();
            std::fs::write(
                project_root.join("src/fail.py"),
                "import sys\nprint('failing', file=sys.stderr)\nsys.exit(7)\n",
            )
            .unwrap();
            std::fs::write(
                project_root.join("src/hang.py"),
                "import time\ntime.sleep(30)\n",
            )
            .unwrap();

            // 1. Restricted workspace -> preview & run both refused, zero spawns
            let req_ok = ExecutionRequest {
                schema_version: 1,
                execution_id: "se_py_1".into(),
                project_id: proj_id.clone(),
                session_id: "sess_se".into(),
                runtime: "python".into(),
                entry_point: "src/main.py".into(),
                timeout_ms: 5_000,
                permission_profile_id: "prof_se".into(),
                arguments_summary: "[\"alpha\",\"beta\"]".into(),
            };
            assert!(
                execution_status_inner(
                    &studio,
                    StageAExecutionStatusInput {
                        project_id: proj_id.clone(),
                        preview_request: Some(req_ok.clone()),
                    },
                )
                .await
                .is_err()
            );
            assert!(
                execution_run_inner(
                    &studio,
                    StageAExecutionRunInput {
                        request: req_ok.clone(),
                        operator_confirmed: true,
                        consent_id: None,
                        approved_preview_id: Some("fake-preview".into()),
                        approved_preview_digest: Some("0".repeat(64)),
                        approved_preview_expires_at_epoch_ms: None,
                    },
                )
                .await
                .is_err()
            );

            // Trust workspace & issue grant
            studio
                .store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();
            let future = SystemTime::now() + Duration::from_secs(600);
            studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteRuntime, future)
                .await
                .unwrap();

            // 2. Traversal & external package import rejected before preview
            let mut req_trav = req_ok.clone();
            req_trav.entry_point = "../escape.py".into();
            assert!(
                execution_status_inner(
                    &studio,
                    StageAExecutionStatusInput {
                        project_id: proj_id.clone(),
                        preview_request: Some(req_trav),
                    },
                )
                .await
                .is_err()
            );
            let mut req_bad_imp = req_ok.clone();
            req_bad_imp.entry_point = "src/bad_import.py".into();
            assert!(
                execution_status_inner(
                    &studio,
                    StageAExecutionStatusInput {
                        project_id: proj_id.clone(),
                        preview_request: Some(req_bad_imp),
                    },
                )
                .await
                .is_err()
            );

            // 3. Tampered dependency after preview -> zero spawns
            let prev_tamper = execution_status_inner(
                &studio,
                StageAExecutionStatusInput {
                    project_id: proj_id.clone(),
                    preview_request: Some(req_ok.clone()),
                },
            )
            .await
            .unwrap()
            .preview
            .unwrap();
            let orig_helper = std::fs::read_to_string(project_root.join("src/helper.py")).unwrap();
            std::fs::write(
                project_root.join("src/helper.py"),
                format!("{orig_helper}# tampered\n"),
            )
            .unwrap();
            assert!(
                execution_run_inner(
                    &studio,
                    StageAExecutionRunInput {
                        request: req_ok.clone(),
                        operator_confirmed: true,
                        consent_id: None,
                        approved_preview_id: Some(prev_tamper.preview_id),
                        approved_preview_digest: Some(prev_tamper.preview_digest),
                        approved_preview_expires_at_epoch_ms: None,
                    },
                )
                .await
                .is_err()
            );
            std::fs::write(project_root.join("src/helper.py"), orig_helper).unwrap();
            assert_eq!(
                studio
                    .execution_state
                    .lock()
                    .await
                    .external_worker_spawn_attempts
                    .load(Ordering::Acquire),
                0
            );

            // 4. Valid Python workspace execution
            let prev_ok = execution_status_inner(
                &studio,
                StageAExecutionStatusInput {
                    project_id: proj_id.clone(),
                    preview_request: Some(req_ok.clone()),
                },
            )
            .await
            .unwrap()
            .preview
            .unwrap();
            let res_ok = execution_run_inner(
                &studio,
                StageAExecutionRunInput {
                    request: req_ok.clone(),
                    operator_confirmed: true,
                    consent_id: None,
                    approved_preview_id: Some(prev_ok.preview_id.clone()),
                    approved_preview_digest: Some(prev_ok.preview_digest.clone()),
                    approved_preview_expires_at_epoch_ms: None,
                },
            )
            .await
            .unwrap();
            assert_eq!(res_ok.lifecycle, "completed");
            assert_eq!(res_ok.rpc_outcome, "SUCCEEDED");
            assert_eq!(res_ok.provenance, "controlled-stage-e-python-workspace");
            let combined = res_ok
                .logs
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            assert!(combined.contains("\"flags\": [1, 1, 1, 1]"), "{combined}");
            assert!(combined.contains("\"site\": false"), "{combined}");
            assert!(combined.contains("\"val\": 120"), "{combined}");
            assert!(combined.contains("\"args\": [\"alpha\", \"beta\"]"), "{combined}");
            assert!(!project_root.join("src/__pycache__").exists());

            // 5. Replay same preview -> refused
            assert!(
                execution_run_inner(
                    &studio,
                    StageAExecutionRunInput {
                        request: req_ok,
                        operator_confirmed: true,
                        consent_id: None,
                        approved_preview_id: Some(prev_ok.preview_id),
                        approved_preview_digest: Some(prev_ok.preview_digest),
                        approved_preview_expires_at_epoch_ms: None,
                    },
                )
                .await
                .is_err()
            );

            // 6. Non-zero exit -> failed / WORKER_NONZERO_EXIT
            let req_fail = ExecutionRequest {
                schema_version: 1,
                execution_id: "se_py_fail".into(),
                project_id: proj_id.clone(),
                session_id: "sess_se".into(),
                runtime: "python".into(),
                entry_point: "src/fail.py".into(),
                timeout_ms: 5_000,
                permission_profile_id: "prof_se".into(),
                arguments_summary: "[]".into(),
            };
            let prev_fail = execution_status_inner(
                &studio,
                StageAExecutionStatusInput {
                    project_id: proj_id.clone(),
                    preview_request: Some(req_fail.clone()),
                },
            )
            .await
            .unwrap()
            .preview
            .unwrap();
            let res_fail = execution_run_inner(
                &studio,
                StageAExecutionRunInput {
                    request: req_fail,
                    operator_confirmed: true,
                    consent_id: None,
                    approved_preview_id: Some(prev_fail.preview_id),
                    approved_preview_digest: Some(prev_fail.preview_digest),
                    approved_preview_expires_at_epoch_ms: None,
                },
            )
            .await
            .unwrap();
            assert_eq!(res_fail.lifecycle, "failed");
            assert_eq!(res_fail.error_code, "WORKER_NONZERO_EXIT");

            // 7. Timeout -> unknown / UNKNOWN / recoveryRequired
            let req_hang = ExecutionRequest {
                schema_version: 1,
                execution_id: "se_py_hang".into(),
                project_id: proj_id.clone(),
                session_id: "sess_se".into(),
                runtime: "python".into(),
                entry_point: "src/hang.py".into(),
                timeout_ms: 400,
                permission_profile_id: "prof_se".into(),
                arguments_summary: "[]".into(),
            };
            let prev_hang = execution_status_inner(
                &studio,
                StageAExecutionStatusInput {
                    project_id: proj_id.clone(),
                    preview_request: Some(req_hang.clone()),
                },
            )
            .await
            .unwrap()
            .preview
            .unwrap();
            let res_hang = execution_run_inner(
                &studio,
                StageAExecutionRunInput {
                    request: req_hang,
                    operator_confirmed: true,
                    consent_id: None,
                    approved_preview_id: Some(prev_hang.preview_id),
                    approved_preview_digest: Some(prev_hang.preview_digest),
                    approved_preview_expires_at_epoch_ms: None,
                },
            )
            .await
            .unwrap();
            assert_eq!(res_hang.lifecycle, "unknown");
            assert_eq!(res_hang.rpc_outcome, "UNKNOWN");
            assert!(res_hang.recovery_required);

            drop(studio);
            let _ = std::fs::remove_dir_all(dir);
        });
    }

    #[test]
    fn f3_production_gate_remains_disabled_and_denials_spawn_zero_processes() {
        assert!(!ExternalBatchPolicy::production().external_batch_enabled);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (studio, dir, proj_id) = disposable_studio("f3_denials").await;
            let project_root = {
                studio
                    .workbench_services
                    .lock()
                    .await
                    .get(&proj_id)
                    .unwrap()
                    .workspace_root()
                    .to_path_buf()
            };
            let prebuilt = project_root.join("prebuilt");
            std::fs::create_dir_all(&prebuilt).unwrap();
            let fixture_bin = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .and_then(|p| p.parent())
                .and_then(|p| p.parent())
                .unwrap()
                .join(r"native\src\MacroVix.SyntheticWorker\bin\Debug\net10.0");
            for fname in [
                "MacroVix.SyntheticWorker.dll",
                "MacroVix.SyntheticWorker.runtimeconfig.json",
                "MacroVix.SyntheticWorker.deps.json",
            ] {
                std::fs::copy(fixture_bin.join(fname), prebuilt.join(fname)).unwrap();
            }

            let preview_for = |exec_id: &str| ExecutionRequest {
                schema_version: 1,
                execution_id: exec_id.to_string(),
                project_id: proj_id.clone(),
                session_id: "batch_b_deny".to_string(),
                runtime: "dotnet".to_string(),
                entry_point: "prebuilt/MacroVix.SyntheticWorker.dll".to_string(),
                timeout_ms: 5_000,
                permission_profile_id: "prof_batch".to_string(),
                arguments_summary: "[]".to_string(),
            };

            // 1. Production gate always refuses even when caller attempts dispatch.
            let prod_res = batch_external_run_inner(
                &studio,
                BatchExternalRunInput {
                    project_id: proj_id.clone(),
                    batch_id: "b_deny_prod".into(),
                    max_concurrency: 1,
                    operator_confirmed: true,
                    collision_policy: "fail".into(),
                    existing_outputs: vec![],
                    items: vec![BatchExternalItemInput {
                        item_id: "i1".into(),
                        runtime: "dotnet".into(),
                        entry_point: "prebuilt/MacroVix.SyntheticWorker.dll".into(),
                        timeout_ms: 5_000,
                        arguments_summary: "[]".into(),
                        broker_output_path: Some("out/a.json".into()),
                        approved_preview_id: None,
                        approved_preview_digest: None,
                        approved_preview_expires_at_epoch_ms: None,
                        consent_id: None,
                    }],
                },
                ExternalBatchPolicy::production(),
            )
            .await;
            assert!(prod_res.is_err());

            // Grant + trust so enabled-policy negative checks reach preview/consent/policy validation.
            let enabled = ExternalBatchPolicy {
                external_batch_enabled: true,
            };
            studio
                .store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();
            let future = SystemTime::now() + Duration::from_secs(600);
            studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteRuntime, future)
                .await
                .unwrap();

            let p1 = execution_status_inner(
                &studio,
                StageAExecutionStatusInput {
                    project_id: proj_id.clone(),
                    preview_request: Some(preview_for("batch_b_deny_i1")),
                },
            )
            .await
            .unwrap()
            .preview
            .unwrap();
            let p2 = execution_status_inner(
                &studio,
                StageAExecutionStatusInput {
                    project_id: proj_id.clone(),
                    preview_request: Some(preview_for("batch_b_deny_i2")),
                },
            )
            .await
            .unwrap()
            .preview
            .unwrap();

            // 2. Wildcard/shared preview across two items refused.
            let shared_preview = batch_external_run_inner(
                &studio,
                BatchExternalRunInput {
                    project_id: proj_id.clone(),
                    batch_id: "b_deny".into(),
                    max_concurrency: 2,
                    operator_confirmed: true,
                    collision_policy: "fail".into(),
                    existing_outputs: vec![],
                    items: vec![
                        BatchExternalItemInput {
                            item_id: "i1".into(),
                            runtime: "dotnet".into(),
                            entry_point: "prebuilt/MacroVix.SyntheticWorker.dll".into(),
                            timeout_ms: 5_000,
                            arguments_summary: "[]".into(),
                            broker_output_path: Some("out/a.json".into()),
                            approved_preview_id: Some(p1.preview_id.clone()),
                            approved_preview_digest: Some(p1.preview_digest.clone()),
                            approved_preview_expires_at_epoch_ms: None,
                            consent_id: None,
                        },
                        BatchExternalItemInput {
                            item_id: "i2".into(),
                            runtime: "dotnet".into(),
                            entry_point: "prebuilt/MacroVix.SyntheticWorker.dll".into(),
                            timeout_ms: 5_000,
                            arguments_summary: "[]".into(),
                            broker_output_path: Some("out/b.json".into()),
                            approved_preview_id: Some(p1.preview_id.clone()),
                            approved_preview_digest: Some(p1.preview_digest.clone()),
                            approved_preview_expires_at_epoch_ms: None,
                            consent_id: None,
                        },
                    ],
                },
                enabled,
            )
            .await;
            assert!(shared_preview.is_err());

            // 3. Traversal batch_id, missing preview, excessive concurrency, and traversal broker_output_path refused.
            for (batch_id, max_c, out_path, prev_id, prev_dig) in [
                (
                    "../escape",
                    1,
                    "out/a.json",
                    Some(p1.preview_id.clone()),
                    Some(p1.preview_digest.clone()),
                ),
                (
                    "b_deny",
                    3,
                    "out/a.json",
                    Some(p1.preview_id.clone()),
                    Some(p1.preview_digest.clone()),
                ),
                (
                    "b_deny",
                    1,
                    "../outside.json",
                    Some(p1.preview_id.clone()),
                    Some(p1.preview_digest.clone()),
                ),
                ("b_deny", 1, "out/a.json", None, None),
                (
                    "b_deny",
                    1,
                    "out/a.json",
                    Some(p2.preview_id.clone()),
                    Some("tampered".into()),
                ),
            ] {
                let res = batch_external_run_inner(
                    &studio,
                    BatchExternalRunInput {
                        project_id: proj_id.clone(),
                        batch_id: batch_id.into(),
                        max_concurrency: max_c,
                        operator_confirmed: true,
                        collision_policy: "fail".into(),
                        existing_outputs: vec![],
                        items: vec![BatchExternalItemInput {
                            item_id: "i1".into(),
                            runtime: "dotnet".into(),
                            entry_point: "prebuilt/MacroVix.SyntheticWorker.dll".into(),
                            timeout_ms: 5_000,
                            arguments_summary: "[]".into(),
                            broker_output_path: Some(out_path.into()),
                            approved_preview_id: prev_id,
                            approved_preview_digest: prev_dig,
                            approved_preview_expires_at_epoch_ms: None,
                            consent_id: None,
                        }],
                    },
                    enabled,
                )
                .await;
                assert!(res.is_err(), "invalid batch configuration must fail closed");
            }

            assert_eq!(
                studio
                    .execution_state
                    .lock()
                    .await
                    .external_worker_spawn_attempts
                    .load(Ordering::Acquire),
                0
            );
            assert!(
                studio
                    .store
                    .get_batch_run("b_deny", WORKSPACE, BROKER_ACTOR)
                    .await
                    .unwrap()
                    .is_none()
            );

            drop(studio);
            let _ = std::fs::remove_dir_all(dir);
        });
    }

    #[test]
    fn f3_bounded_concurrent_batch_persistence_collisions_and_unknown_halt() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (studio, dir, proj_id) = disposable_studio("f3_exec").await;
            let project_root = {
                studio
                    .workbench_services
                    .lock()
                    .await
                    .get(&proj_id)
                    .unwrap()
                    .workspace_root()
                    .to_path_buf()
            };
            let prebuilt = project_root.join("prebuilt");
            std::fs::create_dir_all(&prebuilt).unwrap();
            let fixture_bin = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .and_then(|p| p.parent())
                .and_then(|p| p.parent())
                .unwrap()
                .join(r"native\src\MacroVix.SyntheticWorker\bin\Debug\net10.0");
            for fname in [
                "MacroVix.SyntheticWorker.dll",
                "MacroVix.SyntheticWorker.runtimeconfig.json",
                "MacroVix.SyntheticWorker.deps.json",
            ] {
                std::fs::copy(fixture_bin.join(fname), prebuilt.join(fname)).unwrap();
            }

            studio
                .store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();
            let future = SystemTime::now() + Duration::from_secs(600);
            studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteRuntime, future)
                .await
                .unwrap();
            let enabled = ExternalBatchPolicy {
                external_batch_enabled: true,
            };

            let make_preview = |exec_id: &str, timeout_ms: u32| {
                let s = &studio;
                let pid = proj_id.clone();
                let eid = exec_id.to_string();
                async move {
                    execution_status_inner(
                        s,
                        StageAExecutionStatusInput {
                            project_id: pid.clone(),
                            preview_request: Some(ExecutionRequest {
                                schema_version: 1,
                                execution_id: eid,
                                project_id: pid,
                                session_id: "batch_sess".into(),
                                runtime: "dotnet".into(),
                                entry_point: "prebuilt/MacroVix.SyntheticWorker.dll".into(),
                                timeout_ms,
                                permission_profile_id: "prof_batch".into(),
                                arguments_summary: "[]".into(),
                            }),
                        },
                    )
                    .await
                    .unwrap()
                    .preview
                    .unwrap()
                }
            };

            // 1. Concurrent batch (max_concurrency = 2) with collision skip + shared global semaphore check.
            let p1 = make_preview("batch_b_ok_i1", 10_000).await;
            let p2 = make_preview("batch_b_ok_i2", 10_000).await;
            let p3 = make_preview("batch_b_ok_i3", 10_000).await;
            let held_permit = Arc::clone(
                &studio
                    .execution_state
                    .lock()
                    .await
                    .external_runtime_semaphore,
            )
            .acquire_owned()
            .await
            .unwrap();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(80)).await;
                drop(held_permit);
            });

            let ok_out = batch_external_run_inner(
                &studio,
                BatchExternalRunInput {
                    project_id: proj_id.clone(),
                    batch_id: "b_ok".into(),
                    max_concurrency: 2,
                    operator_confirmed: true,
                    collision_policy: "skip".into(),
                    existing_outputs: vec!["out/existing.json".into()],
                    items: vec![
                        BatchExternalItemInput {
                            item_id: "i1".into(),
                            runtime: "dotnet".into(),
                            entry_point: "prebuilt/MacroVix.SyntheticWorker.dll".into(),
                            timeout_ms: 10_000,
                            arguments_summary: "[]".into(),
                            broker_output_path: Some("out/one.json".into()),
                            approved_preview_id: Some(p1.preview_id),
                            approved_preview_digest: Some(p1.preview_digest),
                            approved_preview_expires_at_epoch_ms: None,
                            consent_id: None,
                        },
                        BatchExternalItemInput {
                            item_id: "i2".into(),
                            runtime: "dotnet".into(),
                            entry_point: "prebuilt/MacroVix.SyntheticWorker.dll".into(),
                            timeout_ms: 10_000,
                            arguments_summary: "[]".into(),
                            broker_output_path: Some("out/existing.json".into()),
                            approved_preview_id: Some(p2.preview_id),
                            approved_preview_digest: Some(p2.preview_digest),
                            approved_preview_expires_at_epoch_ms: None,
                            consent_id: None,
                        },
                        BatchExternalItemInput {
                            item_id: "i3".into(),
                            runtime: "dotnet".into(),
                            entry_point: "prebuilt/MacroVix.SyntheticWorker.dll".into(),
                            timeout_ms: 10_000,
                            arguments_summary: "[]".into(),
                            broker_output_path: Some("out/three.json".into()),
                            approved_preview_id: Some(p3.preview_id),
                            approved_preview_digest: Some(p3.preview_digest),
                            approved_preview_expires_at_epoch_ms: None,
                            consent_id: None,
                        },
                    ],
                },
                enabled,
            )
            .await
            .unwrap();
            assert!(!ok_out.halted_on_unknown);
            assert_eq!(ok_out.outcomes[0].lifecycle, "completed");
            assert_eq!(
                ok_out.outcomes[0].execution_id.as_deref(),
                Some("batch_b_ok_i1")
            );
            assert_eq!(
                ok_out.outcomes[0].consent_id.as_deref(),
                Some("consent_batch_b_ok_i1")
            );
            assert_eq!(ok_out.outcomes[1].lifecycle, "skipped");
            assert_eq!(ok_out.outcomes[1].error_code, "BROKER_OUTPUT_COLLISION");
            assert_eq!(ok_out.outcomes[2].lifecycle, "completed");
            assert_eq!(
                studio
                    .execution_state
                    .lock()
                    .await
                    .external_worker_spawn_attempts
                    .load(Ordering::Acquire),
                2
            );

            let db_batch = studio
                .store
                .get_batch_run("b_ok", WORKSPACE, BROKER_ACTOR)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(db_batch.lifecycle, "completed");
            assert_eq!(db_batch.max_concurrency, 2);
            assert_eq!(db_batch.completed_count, 2);
            let db_items = studio.store.list_batch_items("b_ok").await.unwrap();
            assert_eq!(db_items[0].execution_id.as_deref(), Some("batch_b_ok_i1"));
            assert_eq!(
                db_items[0].consent_id.as_deref(),
                Some("consent_batch_b_ok_i1")
            );
            assert!(db_items[1].execution_id.is_none());

            // 2. Collision `stop` policy halts remaining item without spawning.
            let ps1 = make_preview("batch_b_stop_s1", 10_000).await;
            let ps2 = make_preview("batch_b_stop_s2", 10_000).await;
            let stop_out = batch_external_run_inner(
                &studio,
                BatchExternalRunInput {
                    project_id: proj_id.clone(),
                    batch_id: "b_stop".into(),
                    max_concurrency: 1,
                    operator_confirmed: true,
                    collision_policy: "stop".into(),
                    existing_outputs: vec!["out/stop.json".into()],
                    items: vec![
                        BatchExternalItemInput {
                            item_id: "s1".into(),
                            runtime: "dotnet".into(),
                            entry_point: "prebuilt/MacroVix.SyntheticWorker.dll".into(),
                            timeout_ms: 10_000,
                            arguments_summary: "[]".into(),
                            broker_output_path: Some("out/stop.json".into()),
                            approved_preview_id: Some(ps1.preview_id),
                            approved_preview_digest: Some(ps1.preview_digest),
                            approved_preview_expires_at_epoch_ms: None,
                            consent_id: None,
                        },
                        BatchExternalItemInput {
                            item_id: "s2".into(),
                            runtime: "dotnet".into(),
                            entry_point: "prebuilt/MacroVix.SyntheticWorker.dll".into(),
                            timeout_ms: 10_000,
                            arguments_summary: "[]".into(),
                            broker_output_path: Some("out/after.json".into()),
                            approved_preview_id: Some(ps2.preview_id),
                            approved_preview_digest: Some(ps2.preview_digest),
                            approved_preview_expires_at_epoch_ms: None,
                            consent_id: None,
                        },
                    ],
                },
                enabled,
            )
            .await
            .unwrap();
            assert_eq!(stop_out.outcomes[0].error_code, "BROKER_OUTPUT_COLLISION");
            assert_eq!(stop_out.outcomes[1].error_code, "STOPPED_ON_COLLISION");
            assert_eq!(
                studio
                    .execution_state
                    .lock()
                    .await
                    .external_worker_spawn_attempts
                    .load(Ordering::Acquire),
                2
            );

            // 3. UNKNOWN timeout in item 1 halts item 2 and blocks subsequent batches until resolved.
            let pu1 = make_preview("batch_b_unk_u1", 1).await;
            let pu2 = make_preview("batch_b_unk_u2", 10_000).await;
            let unk_out = batch_external_run_inner(
                &studio,
                BatchExternalRunInput {
                    project_id: proj_id.clone(),
                    batch_id: "b_unk".into(),
                    max_concurrency: 1,
                    operator_confirmed: true,
                    collision_policy: "fail".into(),
                    existing_outputs: vec![],
                    items: vec![
                        BatchExternalItemInput {
                            item_id: "u1".into(),
                            runtime: "dotnet".into(),
                            entry_point: "prebuilt/MacroVix.SyntheticWorker.dll".into(),
                            timeout_ms: 1,
                            arguments_summary: "[]".into(),
                            broker_output_path: Some("out/u1.json".into()),
                            approved_preview_id: Some(pu1.preview_id),
                            approved_preview_digest: Some(pu1.preview_digest),
                            approved_preview_expires_at_epoch_ms: None,
                            consent_id: None,
                        },
                        BatchExternalItemInput {
                            item_id: "u2".into(),
                            runtime: "dotnet".into(),
                            entry_point: "prebuilt/MacroVix.SyntheticWorker.dll".into(),
                            timeout_ms: 10_000,
                            arguments_summary: "[]".into(),
                            broker_output_path: Some("out/u2.json".into()),
                            approved_preview_id: Some(pu2.preview_id),
                            approved_preview_digest: Some(pu2.preview_digest),
                            approved_preview_expires_at_epoch_ms: None,
                            consent_id: None,
                        },
                    ],
                },
                enabled,
            )
            .await
            .unwrap();
            assert!(unk_out.halted_on_unknown);
            assert_eq!(unk_out.outcomes[0].lifecycle, "unknown");
            assert_eq!(unk_out.outcomes[0].rpc_outcome, "UNKNOWN");
            assert!(unk_out.outcomes[0].recovery_required);
            assert_eq!(unk_out.outcomes[1].lifecycle, "skipped");
            assert_eq!(unk_out.outcomes[1].error_code, "HALTED_ON_UNKNOWN");

            let pn = make_preview("batch_b_next_n1", 10_000).await;
            let blocked_next = batch_external_run_inner(
                &studio,
                BatchExternalRunInput {
                    project_id: proj_id.clone(),
                    batch_id: "b_next".into(),
                    max_concurrency: 1,
                    operator_confirmed: true,
                    collision_policy: "fail".into(),
                    existing_outputs: vec![],
                    items: vec![BatchExternalItemInput {
                        item_id: "n1".into(),
                        runtime: "dotnet".into(),
                        entry_point: "prebuilt/MacroVix.SyntheticWorker.dll".into(),
                        timeout_ms: 10_000,
                        arguments_summary: "[]".into(),
                        broker_output_path: None,
                        approved_preview_id: Some(pn.preview_id),
                        approved_preview_digest: Some(pn.preview_digest),
                        approved_preview_expires_at_epoch_ms: None,
                        consent_id: None,
                    }],
                },
                enabled,
            )
            .await;
            assert!(blocked_next.is_err());

            drop(studio);
            let _ = std::fs::remove_dir_all(dir);
        });
    }

    /// Seed an execution run in the interrupted (UNKNOWN, recovery-required) state
    /// that the in-session UNKNOWN path and startup reconciliation produce.
    async fn seed_unknown_execution_run(
        studio: &Studio,
        execution_id: &str,
        project_id: &str,
        grant_id: i64,
    ) {
        studio
            .store
            .create_execution_run(&NewExecutionRun {
                execution_id,
                workspace_id: WORKSPACE,
                project_id,
                actor: BROKER_ACTOR,
                runtime: "mock",
                session_id: "sess_rec",
                generation: 1,
                grant_id,
                grant_scope: "execute_mock",
                context_id: "ctx_rec",
                created_at: 1000,
            })
            .await
            .unwrap();
        studio
            .store
            .record_dispatch_intent(execution_id, 1, 1005)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE execution_runs
             SET lifecycle = 'unknown', rpc_outcome = 'UNKNOWN', recovery_required = 1,
                 error_code = 'EXECUTION_CANCELLED', updated_at = 1010
             WHERE execution_id = ?",
        )
        .bind(execution_id)
        .execute(studio.store.pool_handle())
        .await
        .unwrap();
    }

    #[test]
    fn execution_recovery_resolution_refusals_then_quiescence_resolution() {
        run_disposable_test(|res| async move {
            let (studio, _dir, proj_id) = disposable_studio("exec_recovery_resolver").await;
            res.own_pool(studio.store.pool_handle());
            studio
                .store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();

            let exec_id = "exec_recovery_resolver_1";
            let future = SystemTime::now() + std::time::Duration::from_secs(600);
            let mock_grant = studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteMock, future)
                .await
                .unwrap();
            seed_unknown_execution_run(&studio, exec_id, &proj_id, mock_grant).await;

            // Refusal: operator confirmation is mandatory.
            let err = execution_resolve_recovery_inner(&studio, exec_id, false)
                .await
                .unwrap_err();
            assert!(
                err.contains("operator execution recovery confirmation"),
                "unexpected error: {err}"
            );

            // Refusal: a live, unexpired execute_runtime grant is required.
            let err = execution_resolve_recovery_inner(&studio, exec_id, true)
                .await
                .unwrap_err();
            assert!(err.contains("execute_runtime grant is required"), "{err}");
            studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteRuntime, future)
                .await
                .unwrap();

            // Refusal: no durable witness, no resolution.
            let err = execution_resolve_recovery_inner(&studio, exec_id, true)
                .await
                .unwrap_err();
            assert!(
                err.contains("without a durable execution process witness"),
                "unexpected error: {err}"
            );

            // Durable proven quiescence witness -> resolution clears the gate.
            let witness_id = studio
                .store
                .record_execution_process_witness(exec_id, 4242, 99999, 1020)
                .await
                .unwrap();
            studio
                .store
                .finalize_execution_process_witness(witness_id, 1025, Some(1), true, Some(0))
                .await
                .unwrap();
            let output = execution_resolve_recovery_inner(&studio, exec_id, true)
                .await
                .unwrap();
            assert!(output.resolved);
            assert_eq!(output.evidence_kind, "job_object_quiescence_witness");
            assert_eq!(output.historical_lifecycle, "unknown");
            assert!(
                studio
                    .store
                    .unresolved_recovery_runs(WORKSPACE)
                    .await
                    .unwrap()
                    .is_empty(),
                "resolution must clear the unresolved recovery gate"
            );

            // Single-shot: a second resolution attempt is refused.
            assert!(
                execution_resolve_recovery_inner(&studio, exec_id, true)
                    .await
                    .is_err()
            );
        });
    }

    #[test]
    fn execution_recovery_live_worker_refused_then_crash_window_resolved_by_os_exit() {
        use macrovix_execution_manager::external_worker::RetainedProcessHandle;
        use std::path::Path;

        run_disposable_test(|res| async move {
            let (studio, dir, proj_id) = disposable_studio("exec_recovery_crash").await;
            res.own_dir(dir.clone());
            res.own_pool(studio.store.pool_handle());
            studio
                .store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();
            let future = SystemTime::now() + std::time::Duration::from_secs(600);
            let mock_grant = studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteMock, future)
                .await
                .unwrap();
            studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteRuntime, future)
                .await
                .unwrap();

            let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .parent()
                .unwrap();
            let helper_exe = repo_root.join(r"target\debug\examples\worker_owner_helper.exe");
            let node_mjs = repo_root.join(r"tools\workers\synthetic-node-worker.mjs");
            assert!(helper_exe.exists() && node_mjs.exists());

            let work_dir = dir.join("crash_work");
            std::fs::create_dir_all(&work_dir).unwrap();
            let ready_file = work_dir.join("ready.json");
            let late_target = work_dir.join("late_node.txt");

            let mut helper = spawn_owner_helper(
                &helper_exe,
                &[
                    Path::new("javascript"),
                    &node_mjs,
                    &work_dir,
                    &ready_file,
                    &late_target,
                ],
            );
            let (ready, _) =
                await_owner_helper_ready(&mut helper, &ready_file, OWNER_HELPER_READY_TIMEOUT)
                    .await;
            let worker_pid = ready_pid(&ready, "workerPid");
            // The retained kernel handle pins the process record, so the identity
            // stays observable across both the live check and the post-exit check.
            let worker_handle = RetainedProcessHandle::retain(worker_pid).unwrap();
            let worker_ctime = worker_handle.creation_time_100ns;

            // Live contained worker: recovery resolution must be refused.
            let exec_live = "exec_recovery_crash_live";
            seed_unknown_execution_run(&studio, exec_live, &proj_id, mock_grant).await;
            studio
                .store
                .record_execution_process_witness(exec_live, worker_pid, worker_ctime, 1020)
                .await
                .unwrap();
            let err = execution_resolve_recovery_inner(&studio, exec_live, true)
                .await
                .unwrap_err();
            assert!(err.contains("still active"), "unexpected error: {err}");

            // Crash window: the worker dies with its owner; the unfinalized witness
            // identity is OS-verified as exited and the resolution mints
            // os_kernel_process_exit_verified evidence.
            helper.kill().unwrap();
            let _ = helper.wait();
            let _ = worker_handle
                .wait_signalled(std::time::Duration::from_secs(3))
                .expect("contained worker exited with its owner");
            let exec_crash = "exec_recovery_crash_win";
            seed_unknown_execution_run(&studio, exec_crash, &proj_id, mock_grant).await;
            studio
                .store
                .record_execution_process_witness(exec_crash, worker_pid, worker_ctime, 1030)
                .await
                .unwrap();
            let output = execution_resolve_recovery_inner(&studio, exec_crash, true)
                .await
                .unwrap();
            assert_eq!(output.evidence_kind, "os_kernel_process_exit_verified");
            assert_eq!(output.historical_lifecycle, "unknown");
            let remaining = studio
                .store
                .unresolved_recovery_runs(WORKSPACE)
                .await
                .unwrap();
            assert_eq!(
                remaining.len(),
                1,
                "only the still-unresolved live run remains"
            );
            assert_eq!(remaining[0].execution_id, exec_live);
        });
    }

    #[test]
    fn batch_recovery_resolution_refusals_then_clearance() {
        run_disposable_test(|res| async move {
            let (studio, _dir, proj_id) = disposable_studio("batch_recovery_resolver").await;
            res.own_pool(studio.store.pool_handle());
            studio
                .store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();

            let future = SystemTime::now() + std::time::Duration::from_secs(600);
            let mock_grant = studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteMock, future)
                .await
                .unwrap();

            // The recovery batch is created before any unresolved recovery gate
            // exists (creation refuses while a gate is present).
            let items = vec![ExternalBatchItemInit {
                item_id: "i1",
                runtime: "nodejs",
                item_order: 0,
                source_path: "worker.mjs",
                output_path: "out/i1.json",
            }];
            studio
                .store
                .create_external_batch_run(
                    "b_rec",
                    WORKSPACE,
                    &proj_id,
                    BROKER_ACTOR,
                    "nodejs",
                    "fail",
                    1,
                    1000,
                    &items,
                )
                .await
                .unwrap();

            // A finished batch is not awaiting recovery and must be refused.
            let clean_items = vec![ExternalBatchItemInit {
                item_id: "c1",
                runtime: "nodejs",
                item_order: 0,
                source_path: "worker.mjs",
                output_path: "out/c1.json",
            }];
            studio
                .store
                .create_external_batch_run(
                    "b_clean",
                    WORKSPACE,
                    &proj_id,
                    BROKER_ACTOR,
                    "nodejs",
                    "fail",
                    1,
                    1000,
                    &clean_items,
                )
                .await
                .unwrap();
            studio
                .store
                .finalize_external_batch_run(
                    "b_clean",
                    WORKSPACE,
                    BROKER_ACTOR,
                    "completed",
                    false,
                    false,
                    1,
                    0,
                    1010,
                )
                .await
                .unwrap();

            // Refusal: a live, unexpired execute_runtime grant is required.
            let err = batch_external_resolve_recovery_inner(&studio, "b_clean", true)
                .await
                .unwrap_err();
            assert!(err.contains("execute_runtime grant is required"), "{err}");
            studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::ExecuteRuntime, future)
                .await
                .unwrap();

            // Refusal: the batch is not awaiting recovery.
            let err = batch_external_resolve_recovery_inner(&studio, "b_clean", true)
                .await
                .unwrap_err();
            assert!(
                err.contains("not awaiting recovery"),
                "unexpected error: {err}"
            );

            // Link the recovery batch to an interrupted execution and finalize it
            // into the unknown/recovery state the crash path produces.
            let exec_id = "exec_batch_rec_link";
            seed_unknown_execution_run(&studio, exec_id, &proj_id, mock_grant).await;
            studio
                .store
                .update_external_batch_item(ExternalBatchItemUpdate {
                    batch_id: "b_rec",
                    item_id: "i1",
                    execution_id: Some(exec_id),
                    consent_id: None,
                    lifecycle: "unknown",
                    rpc_outcome: "UNKNOWN",
                    partial_completion: false,
                    recovery_required: true,
                    detail: "Interrupted while running.",
                })
                .await
                .unwrap();
            studio
                .store
                .finalize_external_batch_run(
                    "b_rec",
                    WORKSPACE,
                    BROKER_ACTOR,
                    "unknown",
                    true,
                    true,
                    0,
                    0,
                    1020,
                )
                .await
                .unwrap();

            // Refusal: operator confirmation is mandatory.
            let err = batch_external_resolve_recovery_inner(&studio, "b_rec", false)
                .await
                .unwrap_err();
            assert!(
                err.contains("operator batch recovery confirmation"),
                "unexpected error: {err}"
            );

            // Refusal: the batch coordinator still holds a live batch token.
            studio
                .execution_state
                .lock()
                .await
                .cancel_tokens
                .insert("b_rec".to_string(), Arc::new(AtomicBool::new(false)));
            let err = batch_external_resolve_recovery_inner(&studio, "b_rec", true)
                .await
                .unwrap_err();
            assert!(err.contains("still active"), "unexpected error: {err}");
            studio
                .execution_state
                .lock()
                .await
                .cancel_tokens
                .remove("b_rec");

            // Refusal: the linked execution recovery gate must be resolved first;
            // the store carries the specific cause.
            let evidence = VerifiedBatchRecoveryEvidence::from_reconciled_batch(
                "b_rec".to_string(),
                WORKSPACE.to_string(),
                1030,
                true,
            )
            .unwrap();
            let store_err = studio
                .store
                .resolve_external_batch_recovery("b_rec", WORKSPACE, BROKER_ACTOR, &evidence, 1030)
                .await
                .unwrap_err();
            assert!(
                store_err
                    .to_string()
                    .contains("linked execution recovery gates"),
                "unexpected error: {store_err}"
            );
            let err = batch_external_resolve_recovery_inner(&studio, "b_rec", true)
                .await
                .unwrap_err();
            assert!(
                err.contains("Could not persist batch recovery resolution"),
                "unexpected error: {err}"
            );

            // Resolve the linked execution with proven quiescence (kind A), then
            // the batch clearance succeeds with reconciled-quiescence evidence.
            let witness_id = studio
                .store
                .record_execution_process_witness(exec_id, 4242, 99999, 1020)
                .await
                .unwrap();
            studio
                .store
                .finalize_execution_process_witness(witness_id, 1025, Some(1), true, Some(0))
                .await
                .unwrap();
            let exec_out = execution_resolve_recovery_inner(&studio, exec_id, true)
                .await
                .unwrap();
            assert_eq!(exec_out.evidence_kind, "job_object_quiescence_witness");

            let output = batch_external_resolve_recovery_inner(&studio, "b_rec", true)
                .await
                .unwrap();
            assert!(output.resolved);
            assert_eq!(output.historical_lifecycle, "unknown");
            assert!(output.halted_on_unknown);
            assert_eq!(output.evidence_digest.len(), 64);

            // The historical lifecycle is preserved; only the recovery gates clear.
            let row = studio
                .store
                .get_batch_run("b_rec", WORKSPACE, BROKER_ACTOR)
                .await
                .unwrap()
                .expect("batch row remains");
            assert!(!row.recovery_required);
            assert_eq!(row.lifecycle, "unknown");
            let items_after = studio.store.list_batch_items("b_rec").await.unwrap();
            assert!(items_after.iter().all(|it| !it.recovery_required));

            // Single-shot: a second resolution attempt is refused.
            assert!(
                batch_external_resolve_recovery_inner(&studio, "b_rec", true)
                    .await
                    .is_err()
            );

            // The cleared batch no longer blocks new batch dispatch.
            studio
                .store
                .create_external_batch_run(
                    "b_after",
                    WORKSPACE,
                    &proj_id,
                    BROKER_ACTOR,
                    "nodejs",
                    "fail",
                    1,
                    1100,
                    &items,
                )
                .await
                .unwrap();
        });
    }

    #[test]
    fn batch_synthetic_item_preview_binding_accepts_allowlisted_worker_artifact() {
        // ADR-050 (F3-R1 qualification discovery, deviation from ADR-047 as
        // written): synthetic-action batch items ("sleep", "fail", ...) carry
        // previews whose artifact is the allowlisted worker path, not the action
        // name. The binding check must compare like-for-like so such items
        // dispatch, while a preview bound to any other artifact stays refused.
        let request = |artifact_preview_digest: String| BatchExternalRunInput {
            project_id: "proj_synth".into(),
            batch_id: "b_synth".into(),
            max_concurrency: 1,
            operator_confirmed: true,
            collision_policy: "fail".into(),
            existing_outputs: vec![],
            items: vec![BatchExternalItemInput {
                item_id: "s1".into(),
                runtime: "nodejs".into(),
                entry_point: "sleep".into(),
                timeout_ms: 5_000,
                arguments_summary: "{}".into(),
                broker_output_path: Some("out/s1.json".into()),
                approved_preview_id: Some("pv_synth".into()),
                approved_preview_digest: Some(artifact_preview_digest),
                approved_preview_expires_at_epoch_ms: None,
                consent_id: None,
            }],
        };

        let synthetic_preview =
            |execution_id: &str, artifact_path: &str| AuthoritativeExecutionPreview {
                preview_id: "pv_synth".into(),
                preview_digest: "d".repeat(64),
                actor: BROKER_ACTOR.into(),
                workspace_id: WORKSPACE.into(),
                project_id: "proj_synth".into(),
                execution_id: execution_id.to_string(),
                runtime: "nodejs".into(),
                execution_mode: "syntheticWorker".into(),
                executable_path: String::new(),
                executable_sha256: String::new(),
                artifact_path: artifact_path.to_string(),
                artifact_sha256: String::new(),
                source_revision: String::new(),
                dependency_manifest_sha256: String::new(),
                dependency_paths: Vec::new(),
                canonical_arguments: "{}".into(),
                execution_context_id: "prof_batch".into(),
                working_directory: String::new(),
                timeout_ms: 5_000,
                issued_at_epoch_ms: 1,
                consent_expires_at_epoch_ms: i64::MAX,
            };

        // The synthetic preview binds the allowlisted worker artifact and is accepted.
        let worker_artifact = resolve_allowlisted_worker("nodejs")
            .unwrap()
            .2
            .to_string_lossy()
            .into_owned();
        let mut previews = BTreeMap::new();
        previews.insert(
            "pv_synth".to_string(),
            synthetic_preview("batch_b_synth_s1", &worker_artifact),
        );
        let prepared =
            prepare_external_batch_items(&request("d".repeat(64)), &previews, 1).unwrap();
        assert_eq!(prepared.len(), 1);
        assert_eq!(prepared[0].execution_id, "batch_b_synth_s1");
        assert_eq!(prepared[0].entry_point, "sleep");

        // A preview bound to a different artifact is still refused (binding integrity).
        let mut previews = BTreeMap::new();
        previews.insert(
            "pv_synth".to_string(),
            synthetic_preview("batch_b_synth_s1", "tools/workers/other-worker.mjs"),
        );
        let err = prepare_external_batch_items(&request("d".repeat(64)), &previews, 1).unwrap_err();
        assert_eq!(
            err,
            "Per-item authoritative execution preview binding mismatch (project/execution/runtime/entry/args/timeout)."
        );

        // A project-artifact item still binds to its entry point (unchanged behavior).
        let artifact_request = BatchExternalRunInput {
            project_id: "proj_synth".into(),
            batch_id: "b_art".into(),
            max_concurrency: 1,
            operator_confirmed: true,
            collision_policy: "fail".into(),
            existing_outputs: vec![],
            items: vec![BatchExternalItemInput {
                item_id: "a1".into(),
                runtime: "nodejs".into(),
                entry_point: "src/b.mjs".into(),
                timeout_ms: 5_000,
                arguments_summary: "{}".into(),
                broker_output_path: Some("out/a1.json".into()),
                approved_preview_id: Some("pv_art".into()),
                approved_preview_digest: Some("d".repeat(64)),
                approved_preview_expires_at_epoch_ms: None,
                consent_id: None,
            }],
        };
        let mut previews = BTreeMap::new();
        previews.insert(
            "pv_art".to_string(),
            synthetic_preview("batch_b_art_a1", "src/b.mjs"),
        );
        let prepared = prepare_external_batch_items(&artifact_request, &previews, 1).unwrap();
        assert_eq!(prepared[0].entry_point, "src/b.mjs");
    }
}
