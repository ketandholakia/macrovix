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
use macrovix_database::execution::{BatchItemPersistence, NewExecutionRun, now_unix_ms};
use macrovix_execution_manager::ExecutionManager;
use macrovix_execution_manager::batch::run_mock_batch;
use macrovix_execution_manager::mock_dap::MockDebugAdapter;
use macrovix_execution_manager::state::ExecutionAuthContext;
use macrovix_platform_core::WorkspaceTrust;
use macrovix_protocol::execution::{
    BatchRunRequest, BatchRunResult, BreakpointSpec, DebugSessionStartRequest, DebugSessionStatus,
    DebugStepRequest, ExecutionCancelRequest, ExecutionCancelResult, ExecutionRequest,
    ExecutionResult,
};
use macrovix_security::Scope;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;
use tauri::State;

#[derive(Debug, Default)]
pub struct ExecutionHostState {
    pub manager: ExecutionManager,
    pub dap: MockDebugAdapter,
    pub cancel_tokens: BTreeMap<String, Arc<AtomicBool>>,
    pub generation_counter: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageAExecutionRunInput {
    #[serde(flatten)]
    pub request: ExecutionRequest,
    pub operator_confirmed: bool,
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
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StageAExecutionStatusSnapshot {
    pub project_id: String,
    pub active_runs: usize,
    pub recovery_blocked: bool,
    pub unresolved_recovery_ids: Vec<String>,
    pub recent_runs: Vec<StageARunSummary>,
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

pub(crate) async fn execution_run_inner(
    studio: &Studio,
    input: StageAExecutionRunInput,
) -> Result<ExecutionResult, &'static str> {
    if input.request.runtime != "mock" {
        return Err("Stage A production execution is restricted to runtime = 'mock'.");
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
    let state = studio.execution_state.lock().await;
    Ok(StageAExecutionStatusSnapshot {
        project_id: input.project_id,
        active_runs: state.manager.active_runs(),
        recovery_blocked: state.manager.recovery_blocked() || !unresolved.is_empty(),
        unresolved_recovery_ids: unresolved.into_iter().map(|r| r.execution_id).collect(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use macrovix_platform_core::CapabilityRegistry;
    use macrovix_protocol::CreateProjectRequest;
    use macrovix_protocol::execution::BatchItemRequest;
    use macrovix_workbench::{ProjectService, WorkbenchStore};
    use std::collections::HashMap;
    use std::sync::atomic::AtomicU64;
    use std::time::Duration;
    use tokio::sync::Mutex;

    async fn disposable_studio(tag: &str) -> (Studio, std::path::PathBuf, String) {
        let mut dir = std::env::temp_dir();
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        dir.push(format!("macrovix_exec_cmd_{tag}_{nanos}"));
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

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (studio, dir, proj_id) = disposable_studio("durable_recovery").await;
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

            let mut child = std::process::Command::new(&helper_exe)
                .arg("dotnet")
                .arg(&dotnet_dll)
                .arg(&work_dir)
                .arg(&ready_file)
                .arg(&late_target)
                .spawn()
                .unwrap();

            let deadline = std::time::Instant::now() + Duration::from_secs(15);
            while !ready_file.exists() && std::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let ready: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&ready_file).unwrap()).unwrap();
            let worker_pid = ready["workerPid"].as_u64().unwrap() as u32;
            let descendant_pid = ready["descendantPid"].as_u64().unwrap() as u32;
            assert!(is_process_alive(worker_pid) && is_process_alive(descendant_pid));

            // 3. Abruptly kill owner helper and verify worker + descendant termination
            child.kill().unwrap();
            let _ = child.wait();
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
                    .record_recovery_resolution(exec_id, WORKSPACE, BROKER_ACTOR, "", &"a".repeat(64), 2100)
                    .await
                    .is_err()
            );
            assert!(
                restarted_store
                    .record_recovery_resolution(exec_id, WORKSPACE, BROKER_ACTOR, "witness", "short", 2100)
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
            let _ = std::fs::remove_dir_all(dir);
        });
    }

    #[test]
    fn integrated_nodejs_durable_worker_recovery_and_fabricated_evidence_rejection() {
        use macrovix_execution_manager::external_worker::{
            RetainedProcessHandle, sha256_hex_bytes,
        };
        use std::path::Path;

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (studio, dir, proj_id) = disposable_studio("nodejs_durable_recovery").await;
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

            let mut child = std::process::Command::new(&helper_exe)
                .arg("javascript")
                .arg(&node_mjs)
                .arg(&work_dir)
                .arg(&ready_file)
                .arg(&late_target)
                .spawn()
                .unwrap();

            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
            while !ready_file.exists() && std::time::Instant::now() < deadline {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            let ready: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&ready_file).unwrap()).unwrap();
            let worker_pid = ready["workerPid"].as_u64().unwrap() as u32;
            let descendant_pid = ready["descendantPid"].as_u64().unwrap() as u32;

            // Retain kernel handles before killing owner helper
            let worker_handle = RetainedProcessHandle::retain(worker_pid).unwrap();
            let descendant_handle = RetainedProcessHandle::retain(descendant_pid).unwrap();
            let worker_ctime = worker_handle.creation_time_100ns;
            let desc_ctime = descendant_handle.creation_time_100ns;

            // 3. Abruptly kill owner helper and wait on retained handles
            child.kill().unwrap();
            let _ = child.wait();
            worker_handle
                .wait_signalled(std::time::Duration::from_secs(3))
                .expect("Node.js worker handle signalled");
            descendant_handle
                .wait_signalled(std::time::Duration::from_secs(3))
                .expect("Node.js descendant handle signalled");

            // 4. Restart reconciliation preserves UNKNOWN & blocks replay
            let db_path = dir.join("studio.sqlite3");
            drop(studio);
            let restarted = macrovix_database::Store::open(&db_path).await.unwrap();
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

            // 5. Unverified / fabricated witness (quiescence_proven = false or bad digest) MUST be rejected
            let bound_digest = sha256_hex_bytes(
                format!(
                    "exec={exec_id};runtime=javascript;worker_pid={worker_pid};worker_ctime={worker_ctime};descendant_pid={descendant_pid};descendant_ctime={desc_ctime}"
                )
                .as_bytes(),
            );
            assert!(
                macrovix_database::execution::RecoveryWitnessToken::from_backend_witness(
                    exec_id,
                    "job-object-retained-handle-witness-v1",
                    worker_pid,
                    worker_ctime,
                    descendant_pid,
                    desc_ctime,
                    false,
                    &bound_digest,
                )
                .is_err()
            );
            assert!(
                macrovix_database::execution::RecoveryWitnessToken::from_backend_witness(
                    exec_id,
                    "job-object-retained-handle-witness-v1",
                    worker_pid,
                    worker_ctime,
                    descendant_pid,
                    desc_ctime,
                    true,
                    "not-a-valid-digest",
                )
                .is_err()
            );

            // 6. Trusted backend-minted RecoveryWitnessToken clears unresolved gate while preserving UNKNOWN row
            let token = macrovix_database::execution::RecoveryWitnessToken::from_backend_witness(
                exec_id,
                "job-object-retained-handle-witness-v1",
                worker_pid,
                worker_ctime,
                descendant_pid,
                desc_ctime,
                true,
                &bound_digest,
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
            let _ = std::fs::remove_dir_all(dir);
        });
    }
}
