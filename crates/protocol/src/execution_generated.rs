// Generated from contracts/runtime.schema.json; run pnpm generate:execution.

use serde::{Deserialize, Serialize};

pub const EXECUTION_PROTOCOL_MAJOR: u16 = 1;
pub const EXECUTION_PROTOCOL_MINOR: u16 = 0;

pub type Identifier = String;

pub type RelativePath = String;

pub type EntryPoint = String;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LogLine {
    pub sequence: u32,
    pub text: String,
}

pub type TimeoutMs = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuntimeKind {
    #[serde(rename = "mock")]
    Mock,
    #[serde(rename = "vba")]
    Vba,
    #[serde(rename = "dotnet")]
    Dotnet,
    #[serde(rename = "python")]
    Python,
    #[serde(rename = "javascript")]
    Javascript,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuntimeCapabilityState {
    #[serde(rename = "verified")]
    Verified,
    #[serde(rename = "simulated")]
    Simulated,
    #[serde(rename = "unsupported")]
    Unsupported,
    #[serde(rename = "unknown")]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExecutionLifecycleState {
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "validating")]
    Validating,
    #[serde(rename = "awaitingApproval")]
    AwaitingApproval,
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "cancelled")]
    Cancelled,
    #[serde(rename = "unknown")]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RpcDispatchOutcome {
    #[serde(rename = "NOT_DISPATCHED")]
    NOTDISPATCHED,
    #[serde(rename = "SUCCEEDED")]
    SUCCEEDED,
    #[serde(rename = "FAILED")]
    FAILED,
    #[serde(rename = "UNKNOWN")]
    UNKNOWN,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiagnosticLevel {
    #[serde(rename = "info")]
    Info,
    #[serde(rename = "warning")]
    Warning,
    #[serde(rename = "error")]
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuntimeDescriptor {
    pub id: String,
    pub kind: String,
    pub display_name: String,
    pub provenance: String,
    pub capability_state: String,
    pub supports_debug: bool,
    pub supports_batch: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExecutionRequest {
    pub schema_version: u32,
    pub execution_id: String,
    pub project_id: String,
    pub session_id: String,
    pub runtime: String,
    pub entry_point: String,
    pub timeout_ms: u32,
    pub permission_profile_id: String,
    pub arguments_summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExecutionDiagnosticEvent {
    pub sequence: u32,
    pub level: String,
    pub category: String,
    pub message: String,
    pub source_path: String,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExecutionResult {
    pub execution_id: String,
    pub session_id: String,
    pub runtime: String,
    pub lifecycle: String,
    pub rpc_outcome: String,
    pub provenance: String,
    pub log_line_count: u32,
    pub log_truncated: bool,
    pub logs: Vec<LogLine>,
    pub diagnostics: Vec<ExecutionDiagnosticEvent>,
    pub recovery_required: bool,
    pub error_code: String,
    pub error_message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExecutionCancelRequest {
    pub execution_id: String,
    pub session_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExecutionCancelResult {
    pub execution_id: String,
    pub lifecycle: String,
    pub rpc_outcome: String,
    pub accepted: bool,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DebugSessionState {
    #[serde(rename = "starting")]
    Starting,
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "paused")]
    Paused,
    #[serde(rename = "terminated")]
    Terminated,
    #[serde(rename = "unsupported")]
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DebugStepKind {
    #[serde(rename = "continue")]
    Continue,
    #[serde(rename = "pause")]
    Pause,
    #[serde(rename = "stepOver")]
    StepOver,
    #[serde(rename = "stepInto")]
    StepInto,
    #[serde(rename = "stepOut")]
    StepOut,
    #[serde(rename = "terminate")]
    Terminate,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BreakpointSpec {
    pub id: String,
    pub source_path: String,
    pub line: u32,
    pub verified: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StackFrame {
    pub id: u32,
    pub name: String,
    pub source_path: String,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VariableEntry {
    pub name: String,
    pub type_name: String,
    pub value_preview: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DebugSessionStartRequest {
    pub session_id: String,
    pub project_id: String,
    pub runtime: String,
    pub entry_point: String,
    pub breakpoints: Vec<BreakpointSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DebugStepRequest {
    pub session_id: String,
    pub action: String,
    pub frame_id: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DebugSessionStatus {
    pub session_id: String,
    pub runtime: String,
    pub provenance: String,
    pub state: String,
    pub frames: Vec<StackFrame>,
    pub variables: Vec<VariableEntry>,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BatchCollisionPolicy {
    #[serde(rename = "fail")]
    Fail,
    #[serde(rename = "skip")]
    Skip,
    #[serde(rename = "overwriteWithApproval")]
    OverwriteWithApproval,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BatchItemOutcome {
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "skipped")]
    Skipped,
    #[serde(rename = "collisionRefused")]
    CollisionRefused,
    #[serde(rename = "cancelled")]
    Cancelled,
    #[serde(rename = "unknown")]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BatchItemRequest {
    pub item_id: String,
    pub source_path: String,
    pub output_path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BatchItemResult {
    pub item_id: String,
    pub outcome: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BatchRunRequest {
    pub batch_id: String,
    pub project_id: String,
    pub runtime: String,
    pub collision_policy: String,
    pub items: Vec<BatchItemRequest>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BatchRunResult {
    pub batch_id: String,
    pub provenance: String,
    pub completed_count: u32,
    pub failed_count: u32,
    pub results: Vec<BatchItemResult>,
}

pub const EXECUTION_TYPES: &[&str] = &[
    "Identifier",
    "RelativePath",
    "EntryPoint",
    "LogLine",
    "TimeoutMs",
    "RuntimeKind",
    "RuntimeCapabilityState",
    "ExecutionLifecycleState",
    "RpcDispatchOutcome",
    "DiagnosticLevel",
    "RuntimeDescriptor",
    "ExecutionRequest",
    "ExecutionDiagnosticEvent",
    "ExecutionResult",
    "ExecutionCancelRequest",
    "ExecutionCancelResult",
    "DebugSessionState",
    "DebugStepKind",
    "BreakpointSpec",
    "StackFrame",
    "VariableEntry",
    "DebugSessionStartRequest",
    "DebugStepRequest",
    "DebugSessionStatus",
    "BatchCollisionPolicy",
    "BatchItemOutcome",
    "BatchItemRequest",
    "BatchItemResult",
    "BatchRunRequest",
    "BatchRunResult",
];

pub fn is_known_execution_type(type_: &str) -> bool {
    EXECUTION_TYPES.contains(&type_)
}

pub fn check_execution_value(type_: &str, value: &serde_json::Value) -> Result<(), &'static str> {
    match type_ {
        "Identifier" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 64, "", ""))
            .map(drop),
        "RelativePath" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 260, "", ""))
            .map(drop),
        "EntryPoint" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 256, "", ""))
            .map(drop),
        "LogLine" => {
            let parsed = object::<LogLine>(value)?;
            bounds_log_line(&parsed)
        }
        "TimeoutMs" => parse::<u32>(value)
            .and_then(|parsed| bounded_u32(parsed, 1, 300000))
            .map(drop),
        "RuntimeKind" => parse::<RuntimeKind>(value).map(drop),
        "RuntimeCapabilityState" => parse::<RuntimeCapabilityState>(value).map(drop),
        "ExecutionLifecycleState" => parse::<ExecutionLifecycleState>(value).map(drop),
        "RpcDispatchOutcome" => parse::<RpcDispatchOutcome>(value).map(drop),
        "DiagnosticLevel" => parse::<DiagnosticLevel>(value).map(drop),
        "RuntimeDescriptor" => {
            let parsed = object::<RuntimeDescriptor>(value)?;
            bounds_runtime_descriptor(&parsed)
        }
        "ExecutionRequest" => {
            let parsed = object::<ExecutionRequest>(value)?;
            bounds_execution_request(&parsed)
        }
        "ExecutionDiagnosticEvent" => {
            let parsed = object::<ExecutionDiagnosticEvent>(value)?;
            bounds_execution_diagnostic_event(&parsed)
        }
        "ExecutionResult" => {
            let parsed = object::<ExecutionResult>(value)?;
            bounds_execution_result(&parsed)
        }
        "ExecutionCancelRequest" => {
            let parsed = object::<ExecutionCancelRequest>(value)?;
            bounds_execution_cancel_request(&parsed)
        }
        "ExecutionCancelResult" => {
            let parsed = object::<ExecutionCancelResult>(value)?;
            bounds_execution_cancel_result(&parsed)
        }
        "DebugSessionState" => parse::<DebugSessionState>(value).map(drop),
        "DebugStepKind" => parse::<DebugStepKind>(value).map(drop),
        "BreakpointSpec" => {
            let parsed = object::<BreakpointSpec>(value)?;
            bounds_breakpoint_spec(&parsed)
        }
        "StackFrame" => {
            let parsed = object::<StackFrame>(value)?;
            bounds_stack_frame(&parsed)
        }
        "VariableEntry" => {
            let parsed = object::<VariableEntry>(value)?;
            bounds_variable_entry(&parsed)
        }
        "DebugSessionStartRequest" => {
            let parsed = object::<DebugSessionStartRequest>(value)?;
            bounds_debug_session_start_request(&parsed)
        }
        "DebugStepRequest" => {
            let parsed = object::<DebugStepRequest>(value)?;
            bounds_debug_step_request(&parsed)
        }
        "DebugSessionStatus" => {
            let parsed = object::<DebugSessionStatus>(value)?;
            bounds_debug_session_status(&parsed)
        }
        "BatchCollisionPolicy" => parse::<BatchCollisionPolicy>(value).map(drop),
        "BatchItemOutcome" => parse::<BatchItemOutcome>(value).map(drop),
        "BatchItemRequest" => {
            let parsed = object::<BatchItemRequest>(value)?;
            bounds_batch_item_request(&parsed)
        }
        "BatchItemResult" => {
            let parsed = object::<BatchItemResult>(value)?;
            bounds_batch_item_result(&parsed)
        }
        "BatchRunRequest" => {
            let parsed = object::<BatchRunRequest>(value)?;
            bounds_batch_run_request(&parsed)
        }
        "BatchRunResult" => {
            let parsed = object::<BatchRunResult>(value)?;
            bounds_batch_run_result(&parsed)
        }
        _ => Err("unknown workbench type"),
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Result<T, &'static str> {
    serde_json::from_value(value.clone()).map_err(|_| "contract violation")
}

fn object<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Result<T, &'static str> {
    if !value.is_object() {
        return Err("contract violation");
    }
    parse(value)
}

fn bounded(value: &str, minimum: usize, maximum: usize) -> Result<(), &'static str> {
    // JSON Schema string lengths count code points, not UTF-16 units.
    let length = value.chars().count();
    if length < minimum || length > maximum {
        return Err("contract violation");
    }
    Ok(())
}

fn shaped(
    value: &str,
    minimum: usize,
    maximum: usize,
    prefix: &str,
    tail_charset: &str,
) -> Result<(), &'static str> {
    bounded(value, minimum, maximum)?;
    if !value.starts_with(prefix) {
        return Err("contract violation");
    }
    // An empty charset means "no constraint" (only used by unshaped strings).
    if !tail_charset.is_empty()
        && !value[prefix.len()..]
            .chars()
            .all(|character| tail_charset.contains(character))
    {
        return Err("contract violation");
    }
    Ok(())
}

#[allow(dead_code)]
fn bounded_u64(value: u64, minimum: u64, maximum: u64) -> Result<(), &'static str> {
    if value < minimum || value > maximum {
        return Err("contract violation");
    }
    Ok(())
}

fn bounded_u32(value: u32, minimum: u32, maximum: u32) -> Result<(), &'static str> {
    if value < minimum || value > maximum {
        return Err("contract violation");
    }
    Ok(())
}

fn bounds_log_line(value: &LogLine) -> Result<(), &'static str> {
    bounded_u32(value.sequence, 1, 100000)?;
    bounded(&value.text, 0, 1024)?;
    Ok(())
}

fn bounds_runtime_descriptor(value: &RuntimeDescriptor) -> Result<(), &'static str> {
    bounded(&value.id, 1, 64)?;
    bounded(&value.display_name, 1, 128)?;
    bounded(&value.provenance, 1, 64)?;
    Ok(())
}

fn bounds_execution_request(value: &ExecutionRequest) -> Result<(), &'static str> {
    bounded_u32(value.schema_version, 1, 1)?;
    bounded(&value.execution_id, 1, 64)?;
    bounded(&value.project_id, 1, 64)?;
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.entry_point, 1, 256)?;
    bounded_u32(value.timeout_ms, 1, 300000)?;
    bounded(&value.permission_profile_id, 1, 64)?;
    bounded(&value.arguments_summary, 0, 1024)?;
    Ok(())
}

fn bounds_execution_diagnostic_event(value: &ExecutionDiagnosticEvent) -> Result<(), &'static str> {
    bounded_u32(value.sequence, 1, 100000)?;
    bounded(&value.category, 1, 64)?;
    bounded(&value.message, 1, 512)?;
    bounded(&value.source_path, 0, 260)?;
    bounded_u32(value.line, 0, 1000000)?;
    Ok(())
}

fn bounds_execution_result(value: &ExecutionResult) -> Result<(), &'static str> {
    bounded(&value.execution_id, 1, 64)?;
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.provenance, 1, 64)?;
    bounded_u32(value.log_line_count, 0, 2000)?;
    for item in &value.logs {
        bounds_log_line(item)?;
    }
    for item in &value.diagnostics {
        bounds_execution_diagnostic_event(item)?;
    }
    bounded(&value.error_code, 0, 64)?;
    bounded(&value.error_message, 0, 512)?;
    Ok(())
}

fn bounds_execution_cancel_request(value: &ExecutionCancelRequest) -> Result<(), &'static str> {
    bounded(&value.execution_id, 1, 64)?;
    bounded(&value.session_id, 1, 64)?;
    Ok(())
}

fn bounds_execution_cancel_result(value: &ExecutionCancelResult) -> Result<(), &'static str> {
    bounded(&value.execution_id, 1, 64)?;
    bounded(&value.detail, 1, 256)?;
    Ok(())
}

fn bounds_breakpoint_spec(value: &BreakpointSpec) -> Result<(), &'static str> {
    bounded(&value.id, 1, 64)?;
    bounded(&value.source_path, 1, 260)?;
    bounded_u32(value.line, 1, 1000000)?;
    Ok(())
}

fn bounds_stack_frame(value: &StackFrame) -> Result<(), &'static str> {
    bounded_u32(value.id, 1, 1000)?;
    bounded(&value.name, 1, 128)?;
    bounded(&value.source_path, 1, 260)?;
    bounded_u32(value.line, 1, 1000000)?;
    Ok(())
}

fn bounds_variable_entry(value: &VariableEntry) -> Result<(), &'static str> {
    bounded(&value.name, 1, 64)?;
    bounded(&value.type_name, 1, 64)?;
    bounded(&value.value_preview, 0, 256)?;
    Ok(())
}

fn bounds_debug_session_start_request(
    value: &DebugSessionStartRequest,
) -> Result<(), &'static str> {
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.project_id, 1, 64)?;
    bounded(&value.entry_point, 1, 256)?;
    for item in &value.breakpoints {
        bounds_breakpoint_spec(item)?;
    }
    Ok(())
}

fn bounds_debug_step_request(value: &DebugStepRequest) -> Result<(), &'static str> {
    bounded(&value.session_id, 1, 64)?;
    bounded_u32(value.frame_id, 0, 1000)?;
    Ok(())
}

fn bounds_debug_session_status(value: &DebugSessionStatus) -> Result<(), &'static str> {
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.provenance, 1, 64)?;
    for item in &value.frames {
        bounds_stack_frame(item)?;
    }
    for item in &value.variables {
        bounds_variable_entry(item)?;
    }
    bounded(&value.message, 0, 256)?;
    Ok(())
}

fn bounds_batch_item_request(value: &BatchItemRequest) -> Result<(), &'static str> {
    bounded(&value.item_id, 1, 64)?;
    bounded(&value.source_path, 1, 260)?;
    bounded(&value.output_path, 1, 260)?;
    Ok(())
}

fn bounds_batch_item_result(value: &BatchItemResult) -> Result<(), &'static str> {
    bounded(&value.item_id, 1, 64)?;
    bounded(&value.detail, 0, 256)?;
    Ok(())
}

fn bounds_batch_run_request(value: &BatchRunRequest) -> Result<(), &'static str> {
    bounded(&value.batch_id, 1, 64)?;
    bounded(&value.project_id, 1, 64)?;
    for item in &value.items {
        bounds_batch_item_request(item)?;
    }
    Ok(())
}

fn bounds_batch_run_result(value: &BatchRunResult) -> Result<(), &'static str> {
    bounded(&value.batch_id, 1, 64)?;
    bounded(&value.provenance, 1, 64)?;
    bounded_u32(value.completed_count, 0, 256)?;
    bounded_u32(value.failed_count, 0, 256)?;
    for item in &value.results {
        bounds_batch_item_result(item)?;
    }
    Ok(())
}
