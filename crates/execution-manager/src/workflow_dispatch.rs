use crate::mock_runtime::MOCK_PROVENANCE;
use crate::state::ExecutionAuthContext;
use macrovix_workflow_engine::{
    MAX_INTERPRETER_STEPS, SimulationContext, simulate_workflow, validate_workflow_json,
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::AtomicBool;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDispatchPreview {
    pub workflow_id: String,
    pub node_count: u32,
    pub edge_count: u32,
    pub requires_confirmation: bool,
    pub provenance: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDispatchOutcome {
    pub workflow_id: String,
    pub status: String,
    pub rpc_outcome: String,
    pub steps_executed: u32,
    pub provenance: String,
    pub recovery_required: bool,
    pub detail: String,
}

pub fn preview_workflow_dispatch(
    workflow_json: &str,
    auth: &ExecutionAuthContext,
) -> Result<WorkflowDispatchPreview, &'static str> {
    auth.verify_for_run(false)?;
    let (doc, validation) = validate_workflow_json(workflow_json);
    let Some(wf) = doc else {
        let msg = validation
            .diagnostics
            .first()
            .map_or("Workflow validation failed.", |d| d.message.as_str());
        return Err(if msg.contains("cycle") {
            "Workflow contains an unrestricted cycle."
        } else {
            "Workflow validation failed."
        });
    };
    Ok(WorkflowDispatchPreview {
        workflow_id: wf.id,
        node_count: validation.node_count,
        edge_count: validation.edge_count,
        requires_confirmation: true,
        provenance: MOCK_PROVENANCE.to_string(),
    })
}

pub fn dispatch_workflow_mock(
    workflow_json: &str,
    auth: &ExecutionAuthContext,
    cancel: &AtomicBool,
) -> Result<WorkflowDispatchOutcome, &'static str> {
    if !auth.operator_confirmed {
        return Err("Explicit operator confirmation is required before workflow dispatch.");
    }
    auth.verify_for_run(false)?;
    let (doc, _) = validate_workflow_json(workflow_json);
    let wf = doc.ok_or("Workflow validation failed.")?;

    let sim = simulate_workflow(
        &wf,
        &SimulationContext::default(),
        MAX_INTERPRETER_STEPS,
        cancel,
    );
    let (rpc_outcome, recovery_required, detail) = match sim.status.as_str() {
        "completed" => (
            "SUCCEEDED".to_string(),
            false,
            format!("Dispatched {} mock workflow steps.", sim.steps_executed),
        ),
        "cancelled" => (
            "NOT_DISPATCHED".to_string(),
            false,
            "Workflow dispatch cancelled.".to_string(),
        ),
        "unsupported" => (
            "NOT_DISPATCHED".to_string(),
            false,
            "Workflow contains unsupported offline node (script).".to_string(),
        ),
        "unknown" => (
            "UNKNOWN".to_string(),
            true,
            "Workflow dispatch outcome uncertain; reconciliation required.".to_string(),
        ),
        _ => (
            "FAILED".to_string(),
            false,
            "Workflow dispatch halted without automatic retry.".to_string(),
        ),
    };

    Ok(WorkflowDispatchOutcome {
        workflow_id: wf.id,
        status: sim.status,
        rpc_outcome,
        steps_executed: sim.steps_executed,
        provenance: MOCK_PROVENANCE.to_string(),
        recovery_required,
        detail,
    })
}
