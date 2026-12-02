use crate::limits::{
    BoundedLogBuffer, MAX_PARAMETER_BYTES, MAX_TIMEOUT_MS, push_bounded_diagnostic,
};
use crate::state::{ExecutionAuthContext, ExecutionStateMachine, LifecycleState};
use macrovix_protocol::execution::{ExecutionRequest, ExecutionResult, RuntimeDescriptor};
use std::sync::atomic::{AtomicBool, Ordering};

pub const MOCK_PROVENANCE: &str = "mock-simulated-v1";

pub trait RuntimeProvider {
    fn detect(&self) -> RuntimeDescriptor;
    fn capabilities(&self) -> &'static [&'static str];
    fn validate(
        &self,
        request: &ExecutionRequest,
        auth: &ExecutionAuthContext,
    ) -> Result<(), &'static str>;
    fn build(&self, request: &ExecutionRequest) -> Result<(), &'static str>;
    fn execute(
        &self,
        request: &ExecutionRequest,
        auth: &ExecutionAuthContext,
        cancel: &AtomicBool,
    ) -> ExecutionResult;
    fn cancel(&self, machine: &mut ExecutionStateMachine) -> Result<(), &'static str>;
}

#[derive(Debug, Default)]
pub struct MockRuntimeProvider;

impl RuntimeProvider for MockRuntimeProvider {
    fn detect(&self) -> RuntimeDescriptor {
        RuntimeDescriptor {
            id: "mock-runtime".to_string(),
            kind: "mock".to_string(),
            display_name: "MacroVix Mock Runtime (Offline)".to_string(),
            provenance: MOCK_PROVENANCE.to_string(),
            capability_state: "simulated".to_string(),
            supports_debug: true,
            supports_batch: true,
        }
    }

    fn capabilities(&self) -> &'static [&'static str] {
        &[
            "mock.run",
            "mock.debug",
            "mock.batch",
            "mock.workflowDispatch",
        ]
    }

    fn validate(
        &self,
        request: &ExecutionRequest,
        auth: &ExecutionAuthContext,
    ) -> Result<(), &'static str> {
        if request.schema_version != 1 {
            return Err("Unsupported execution schemaVersion.");
        }
        if request.timeout_ms == 0 || request.timeout_ms > MAX_TIMEOUT_MS {
            return Err("timeoutMs must be 1..=300000.");
        }
        if request.arguments_summary.len() > MAX_PARAMETER_BYTES {
            return Err("Execution parameters exceed 64 KiB limit.");
        }
        if request.runtime != "mock" {
            return Err("MockRuntimeProvider only accepts runtime = 'mock'.");
        }
        auth.verify_for_run(false)
    }

    fn build(&self, request: &ExecutionRequest) -> Result<(), &'static str> {
        if request.entry_point.trim().is_empty() {
            return Err("Empty entry point.");
        }
        Ok(())
    }

    fn execute(
        &self,
        request: &ExecutionRequest,
        auth: &ExecutionAuthContext,
        cancel: &AtomicBool,
    ) -> ExecutionResult {
        let mut machine =
            ExecutionStateMachine::new(request.execution_id.clone(), request.session_id.clone(), 1);
        let mut logs = BoundedLogBuffer::default();
        let mut diagnostics = Vec::new();

        let _ = machine.transition(LifecycleState::Validating, 1);
        if let Err(reason) = self.validate(request, auth) {
            let _ = machine.transition(LifecycleState::Failed, 1);
            push_bounded_diagnostic(&mut diagnostics, "error", "validation", reason, "", 0);
            return ExecutionResult {
                execution_id: request.execution_id.clone(),
                session_id: request.session_id.clone(),
                runtime: request.runtime.clone(),
                lifecycle: machine.state.as_wire().to_string(),
                rpc_outcome: machine.rpc_outcome.as_wire().to_string(),
                provenance: MOCK_PROVENANCE.to_string(),
                log_line_count: 0,
                log_truncated: false,
                logs: Vec::new(),
                diagnostics,
                recovery_required: false,
                error_code: "EXEC_VALIDATION_FAILED".to_string(),
                error_message: reason.to_string(),
            };
        }

        if cancel.load(Ordering::Acquire) {
            let _ = machine.transition(LifecycleState::Cancelled, 1);
            logs.push("[mock] Cancelled before dispatch.");
            return ExecutionResult {
                execution_id: request.execution_id.clone(),
                session_id: request.session_id.clone(),
                runtime: request.runtime.clone(),
                lifecycle: machine.state.as_wire().to_string(),
                rpc_outcome: machine.rpc_outcome.as_wire().to_string(),
                provenance: MOCK_PROVENANCE.to_string(),
                log_line_count: logs.lines().len() as u32,
                log_truncated: logs.truncated(),
                logs: logs.lines().to_vec(),
                diagnostics,
                recovery_required: false,
                error_code: "EXEC_CANCELLED_PRE_DISPATCH".to_string(),
                error_message: "Cancelled before dispatch.".to_string(),
            };
        }

        let _ = machine.transition(LifecycleState::AwaitingApproval, 1);
        if !auth.operator_confirmed {
            let _ = machine.transition(LifecycleState::Failed, 1);
            return ExecutionResult {
                execution_id: request.execution_id.clone(),
                session_id: request.session_id.clone(),
                runtime: request.runtime.clone(),
                lifecycle: machine.state.as_wire().to_string(),
                rpc_outcome: machine.rpc_outcome.as_wire().to_string(),
                provenance: MOCK_PROVENANCE.to_string(),
                log_line_count: 0,
                log_truncated: false,
                logs: Vec::new(),
                diagnostics,
                recovery_required: false,
                error_code: "EXEC_APPROVAL_REQUIRED".to_string(),
                error_message: "Explicit operator confirmation required.".to_string(),
            };
        }

        let _ = machine.transition(LifecycleState::Running, 1);
        logs.push(&format!("[mock] Dispatched {}", request.entry_point));

        match request.entry_point.as_str() {
            "mock.fail" => {
                let _ = machine.transition(LifecycleState::Failed, 1);
                push_bounded_diagnostic(
                    &mut diagnostics,
                    "error",
                    "runtime",
                    "Simulated runtime failure.",
                    "src/Main.bas",
                    12,
                );
                ExecutionResult {
                    execution_id: request.execution_id.clone(),
                    session_id: request.session_id.clone(),
                    runtime: request.runtime.clone(),
                    lifecycle: machine.state.as_wire().to_string(),
                    rpc_outcome: machine.rpc_outcome.as_wire().to_string(),
                    provenance: MOCK_PROVENANCE.to_string(),
                    log_line_count: logs.lines().len() as u32,
                    log_truncated: logs.truncated(),
                    logs: logs.lines().to_vec(),
                    diagnostics,
                    recovery_required: false,
                    error_code: "EXEC_MOCK_FAILURE".to_string(),
                    error_message: "Simulated runtime failure.".to_string(),
                }
            }
            "mock.timeout" | "mock.unknown" | "mock.crash" => {
                let _ = machine.transition(LifecycleState::Unknown, 1);
                logs.push("[mock] Outcome uncertain (UNKNOWN); recovery required, no auto-retry.");
                push_bounded_diagnostic(
                    &mut diagnostics,
                    "error",
                    "recovery",
                    "Dispatched outcome unconfirmed; manual reconciliation required.",
                    "",
                    0,
                );
                ExecutionResult {
                    execution_id: request.execution_id.clone(),
                    session_id: request.session_id.clone(),
                    runtime: request.runtime.clone(),
                    lifecycle: machine.state.as_wire().to_string(),
                    rpc_outcome: machine.rpc_outcome.as_wire().to_string(),
                    provenance: MOCK_PROVENANCE.to_string(),
                    log_line_count: logs.lines().len() as u32,
                    log_truncated: logs.truncated(),
                    logs: logs.lines().to_vec(),
                    diagnostics,
                    recovery_required: true,
                    error_code: "EXEC_OUTCOME_UNKNOWN".to_string(),
                    error_message: "Execution outcome uncertain; reconciliation required."
                        .to_string(),
                }
            }
            "mock.cancelDuring" => {
                let _ = machine.transition(LifecycleState::Cancelled, 1);
                logs.push(
                    "[mock] Interrupted after dispatch -> UNKNOWN (side effects unverified).",
                );
                ExecutionResult {
                    execution_id: request.execution_id.clone(),
                    session_id: request.session_id.clone(),
                    runtime: request.runtime.clone(),
                    lifecycle: machine.state.as_wire().to_string(),
                    rpc_outcome: machine.rpc_outcome.as_wire().to_string(),
                    provenance: MOCK_PROVENANCE.to_string(),
                    log_line_count: logs.lines().len() as u32,
                    log_truncated: logs.truncated(),
                    logs: logs.lines().to_vec(),
                    diagnostics,
                    recovery_required: machine.recovery_required,
                    error_code: "EXEC_INTERRUPTED_UNKNOWN".to_string(),
                    error_message: "Interrupted after dispatch; outcome UNKNOWN.".to_string(),
                }
            }
            _ => {
                let _ = machine.transition(LifecycleState::Completed, 1);
                logs.push("[mock] Completed deterministically (zero native side effects).");
                ExecutionResult {
                    execution_id: request.execution_id.clone(),
                    session_id: request.session_id.clone(),
                    runtime: request.runtime.clone(),
                    lifecycle: machine.state.as_wire().to_string(),
                    rpc_outcome: machine.rpc_outcome.as_wire().to_string(),
                    provenance: MOCK_PROVENANCE.to_string(),
                    log_line_count: logs.lines().len() as u32,
                    log_truncated: logs.truncated(),
                    logs: logs.lines().to_vec(),
                    diagnostics,
                    recovery_required: false,
                    error_code: String::new(),
                    error_message: String::new(),
                }
            }
        }
    }

    fn cancel(&self, machine: &mut ExecutionStateMachine) -> Result<(), &'static str> {
        let generation = machine.generation;
        machine.transition(LifecycleState::Cancelled, generation)
    }
}
