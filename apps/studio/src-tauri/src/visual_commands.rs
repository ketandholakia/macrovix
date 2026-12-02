//! Typed Phase 4 visual form & workflow command handlers (T4-10).
//!
//! Approved exact 4-command increment (`29 -> 33`, `main` window only):
//! * `form_validate`
//! * `form_resolve_events`
//! * `workflow_validate`
//! * `workflow_simulate`
//!
//! Security boundaries:
//! * Every call enforces `authorize_workbench(&studio, false)` and verifies
//!   that `projectId` is a registered project in `Studio.workbench_services`.
//! * Relative paths are strictly validated (no traversal, backslash, device,
//!   or absolute paths) and never touch the filesystem.
//! * `form_resolve_events` queries only the project's in-memory `WorkspaceIndex`.
//! * `workflow_simulate` runs inside `tokio::task::spawn_blocking` against the
//!   pure-Rust `macrovix_workflow_engine` mock `SimulationContext` with bounded
//!   steps (`<= 10_000`), cooperative `AtomicBool` cancellation, and `script`
//!   nodes disabled offline.

use crate::{Studio, workbench_commands::authorize_workbench};
use macrovix_protocol::visual::{
    FormResolveEventsRequest, FormResolveEventsResult, FormValidateRequest, FormValidateResult,
    WorkflowSimulateRequest, WorkflowSimulateResult, WorkflowValidateRequest,
    WorkflowValidateResult, check_visual_value,
};
use macrovix_workbench::forms::{resolve_form_events, validate_form_json};
use macrovix_workflow_engine::{
    MAX_INTERPRETER_STEPS, SimulationContext, simulate_workflow, validate_workflow_json,
};
use serde_json::Value;
use std::sync::atomic::AtomicBool;
use tauri::State;
use tokio::sync::Semaphore;

static SIMULATION_SEMAPHORE: Semaphore = Semaphore::const_new(2);

fn validate_project_and_path(project_id: &str, relative_path: &str) -> Result<(), &'static str> {
    if project_id.trim().is_empty() || project_id.len() > 64 {
        return Err("Invalid project identifier.");
    }
    if relative_path.is_empty()
        || relative_path.len() > 260
        || relative_path.starts_with('/')
        || relative_path.contains('\\')
        || relative_path.contains(':')
        || relative_path
            .split('/')
            .any(|seg| seg.is_empty() || seg == "." || seg == "..")
    {
        return Err("Invalid workspace-relative path.");
    }
    Ok(())
}

async fn ensure_registered_project(studio: &Studio, project_id: &str) -> Result<(), &'static str> {
    authorize_workbench(studio, false).await?;
    let services = studio.workbench_services.lock().await;
    if !services.contains_key(project_id) {
        return Err("Project is not registered in the current workspace.");
    }
    Ok(())
}

pub(crate) async fn form_validate_inner(
    studio: &Studio,
    request: FormValidateRequest,
) -> Result<FormValidateResult, &'static str> {
    validate_project_and_path(&request.project_id, &request.relative_path)?;
    ensure_registered_project(studio, &request.project_id).await?;
    let val: Value = serde_json::to_value(&request).map_err(|_| "Invalid request payload.")?;
    check_visual_value("FormValidateRequest", &val).map_err(|_| "Invalid request payload.")?;
    let (_, result) = validate_form_json(&request.content);
    Ok(result)
}

pub(crate) async fn form_resolve_events_inner(
    studio: &Studio,
    request: FormResolveEventsRequest,
) -> Result<FormResolveEventsResult, &'static str> {
    validate_project_and_path(&request.project_id, &request.relative_path)?;
    ensure_registered_project(studio, &request.project_id).await?;
    let val: Value = serde_json::to_value(&request).map_err(|_| "Invalid request payload.")?;
    check_visual_value("FormResolveEventsRequest", &val).map_err(|_| "Invalid request payload.")?;

    let (doc, validation) = validate_form_json(&request.content);
    let Some(form) = doc else {
        if !validation.valid {
            return Err("Form document failed validation.");
        }
        return Err("Form document failed validation.");
    };

    let indexes = studio
        .language_indexes
        .lock()
        .map_err(|_| "Workspace index unavailable.")?;
    let index = indexes.get(&request.project_id);
    let generation = index.map_or(0, |idx| idx.generation() as u32);
    Ok(resolve_form_events(&form, index, generation))
}

pub(crate) async fn workflow_validate_inner(
    studio: &Studio,
    request: WorkflowValidateRequest,
) -> Result<WorkflowValidateResult, &'static str> {
    validate_project_and_path(&request.project_id, &request.relative_path)?;
    ensure_registered_project(studio, &request.project_id).await?;
    let val: Value = serde_json::to_value(&request).map_err(|_| "Invalid request payload.")?;
    check_visual_value("WorkflowValidateRequest", &val).map_err(|_| "Invalid request payload.")?;
    let (_, result) = validate_workflow_json(&request.content);
    Ok(result)
}

pub(crate) async fn workflow_simulate_inner(
    studio: &Studio,
    request: WorkflowSimulateRequest,
) -> Result<WorkflowSimulateResult, &'static str> {
    validate_project_and_path(&request.project_id, &request.relative_path)?;
    ensure_registered_project(studio, &request.project_id).await?;
    let val: Value = serde_json::to_value(&request).map_err(|_| "Invalid request payload.")?;
    check_visual_value("WorkflowSimulateRequest", &val).map_err(|_| "Invalid request payload.")?;

    let _permit = SIMULATION_SEMAPHORE
        .try_acquire()
        .map_err(|_| "Too many concurrent workflow simulations.")?;
    let content = request.content;
    let max_steps = request.max_steps.clamp(1, MAX_INTERPRETER_STEPS);
    tokio::task::spawn_blocking(move || {
        let (doc, validation) = validate_workflow_json(&content);
        let Some(wf) = doc else {
            return WorkflowSimulateResult {
                mode: "mock-simulation".to_string(),
                status: "failed".to_string(),
                steps_executed: 0,
                truncated: false,
                traces: Vec::new(),
                diagnostics: validation.diagnostics,
            };
        };
        let cancel = AtomicBool::new(false);
        simulate_workflow(&wf, &SimulationContext::default(), max_steps, &cancel)
    })
    .await
    .map_err(|_| "Workflow simulation task failed.")
}

#[tauri::command]
pub async fn form_validate(
    studio: State<'_, Studio>,
    request: FormValidateRequest,
) -> Result<FormValidateResult, &'static str> {
    form_validate_inner(&studio, request).await
}

#[tauri::command]
pub async fn form_resolve_events(
    studio: State<'_, Studio>,
    request: FormResolveEventsRequest,
) -> Result<FormResolveEventsResult, &'static str> {
    form_resolve_events_inner(&studio, request).await
}

#[tauri::command]
pub async fn workflow_validate(
    studio: State<'_, Studio>,
    request: WorkflowValidateRequest,
) -> Result<WorkflowValidateResult, &'static str> {
    workflow_validate_inner(&studio, request).await
}

#[tauri::command]
pub async fn workflow_simulate(
    studio: State<'_, Studio>,
    request: WorkflowSimulateRequest,
) -> Result<WorkflowSimulateResult, &'static str> {
    workflow_simulate_inner(&studio, request).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use macrovix_database::Store;
    use macrovix_platform_core::CapabilityRegistry;
    use serde_json::json;
    use std::collections::{BTreeMap, HashMap};
    use std::sync::atomic::AtomicU64;
    use tokio::sync::Mutex;

    async fn test_studio() -> (Studio, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("mvx-visual-cmd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("visual.sqlite3")).await.unwrap();
        store
            .ensure_workspace(crate::WORKSPACE, &dir)
            .await
            .unwrap();
        let studio = Studio {
            store,
            data_directory: dir.clone(),
            mock: Mutex::new(None),
            capabilities: Mutex::new(CapabilityRegistry::new()),
            workbench_services: Mutex::new(HashMap::new()),
            gate_log: None,
            gate_sequence: AtomicU64::new(0),
            language_indexes: std::sync::Mutex::new(BTreeMap::new()),
            execution_state: Mutex::new(crate::execution_commands::ExecutionHostState::default()),
        };
        (studio, dir)
    }

    #[test]
    fn rejects_unknown_projects_and_path_traversal_and_oversized_payloads() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (studio, dir) = test_studio().await;

            // Unknown project refused
            let err_proj = form_validate_inner(
                &studio,
                FormValidateRequest {
                    project_id: "unknown_proj".to_string(),
                    relative_path: "forms/a.form.json".to_string(),
                    content: "{}".to_string(),
                },
            )
            .await
            .unwrap_err();
            assert!(err_proj.contains("not registered"));

            // Traversal refused before project lookup
            let err_path = workflow_validate_inner(
                &studio,
                WorkflowValidateRequest {
                    project_id: "proj_1".to_string(),
                    relative_path: "../outside.workflow.json".to_string(),
                    content: "{}".to_string(),
                },
            )
            .await
            .unwrap_err();
            assert!(err_path.contains("path"));

            // Register project & test oversized payload refusal
            let proj_dir = dir.join("proj");
            std::fs::create_dir_all(&proj_dir).unwrap();
            studio.workbench_services.lock().await.insert(
                "proj_1".to_string(),
                macrovix_workbench::ProjectService::new(proj_dir),
            );
            let err_size = form_validate_inner(
                &studio,
                FormValidateRequest {
                    project_id: "proj_1".to_string(),
                    relative_path: "forms/big.form.json".to_string(),
                    content: " ".repeat(1_048_577),
                },
            )
            .await
            .unwrap_err();
            assert!(err_size.contains("payload"));

            // Script node simulation returns unsupported
            let sim = workflow_simulate_inner(
                &studio,
                WorkflowSimulateRequest {
                    project_id: "proj_1".to_string(),
                    relative_path: "workflows/s.workflow.json".to_string(),
                    content: json!({
                        "schemaVersion": 1,
                        "id": "wf_s",
                        "nodes": [{ "id": "s1", "type": "script", "config": {} }],
                        "edges": []
                    })
                    .to_string(),
                    max_steps: 100,
                },
            )
            .await
            .unwrap();
            assert_eq!(sim.status, "unsupported");

            // Bounded simulation concurrency (> 2 permits rejected)
            let _p1 = SIMULATION_SEMAPHORE.try_acquire().unwrap();
            let _p2 = SIMULATION_SEMAPHORE.try_acquire().unwrap();
            let err_conc = workflow_simulate_inner(
                &studio,
                WorkflowSimulateRequest {
                    project_id: "proj_1".to_string(),
                    relative_path: "workflows/c.workflow.json".to_string(),
                    content: "{}".to_string(),
                    max_steps: 10,
                },
            )
            .await
            .unwrap_err();
            assert!(err_conc.contains("concurrent"));

            let _ = std::fs::remove_dir_all(&dir);
        });
    }
}
