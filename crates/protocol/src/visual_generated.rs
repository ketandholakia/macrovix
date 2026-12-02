// Generated from contracts/visual.schema.json; run pnpm generate:visual.

use serde::{Deserialize, Serialize};

pub const VISUAL_PROTOCOL_MAJOR: u16 = 1;
pub const VISUAL_PROTOCOL_MINOR: u16 = 0;

pub type ProjectId = String;

pub type RelativePath = String;

pub type Identifier = String;

pub type DisplayLabel = String;

pub type EventHandlerRef = String;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VisualSeverity {
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "warning")]
    Warning,
    #[serde(rename = "info")]
    Info,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlKind {
    #[serde(rename = "label")]
    Label,
    #[serde(rename = "textInput")]
    TextInput,
    #[serde(rename = "multilineInput")]
    MultilineInput,
    #[serde(rename = "button")]
    Button,
    #[serde(rename = "checkbox")]
    Checkbox,
    #[serde(rename = "radioButton")]
    RadioButton,
    #[serde(rename = "comboBox")]
    ComboBox,
    #[serde(rename = "listBox")]
    ListBox,
    #[serde(rename = "numericInput")]
    NumericInput,
    #[serde(rename = "groupBox")]
    GroupBox,
    #[serde(rename = "panel")]
    Panel,
    #[serde(rename = "slider")]
    Slider,
    #[serde(rename = "progressIndicator")]
    ProgressIndicator,
    #[serde(rename = "tabs")]
    Tabs,
    #[serde(rename = "image")]
    Image,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkflowNodeKind {
    #[serde(rename = "trigger")]
    Trigger,
    #[serde(rename = "document")]
    Document,
    #[serde(rename = "selection")]
    Selection,
    #[serde(rename = "shape")]
    Shape,
    #[serde(rename = "export")]
    Export,
    #[serde(rename = "condition")]
    Condition,
    #[serde(rename = "loop")]
    Loop,
    #[serde(rename = "subworkflow")]
    Subworkflow,
    #[serde(rename = "script")]
    Script,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkflowPortType {
    #[serde(rename = "flow")]
    Flow,
    #[serde(rename = "documentRef")]
    DocumentRef,
    #[serde(rename = "selectionRef")]
    SelectionRef,
    #[serde(rename = "shapeRef")]
    ShapeRef,
    #[serde(rename = "boolean")]
    Boolean,
    #[serde(rename = "number")]
    Number,
    #[serde(rename = "string")]
    String,
    #[serde(rename = "any")]
    Any,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkflowVariableType {
    #[serde(rename = "string")]
    String,
    #[serde(rename = "number")]
    Number,
    #[serde(rename = "boolean")]
    Boolean,
    #[serde(rename = "documentRef")]
    DocumentRef,
    #[serde(rename = "selectionRef")]
    SelectionRef,
    #[serde(rename = "shapeRef")]
    ShapeRef,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ValidationDiagnostic {
    pub code: String,
    pub severity: String,
    pub target_id: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FormValidateRequest {
    pub project_id: String,
    pub relative_path: String,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FormValidateResult {
    pub valid: bool,
    pub schema_version: u32,
    pub control_count: u32,
    pub max_depth: u32,
    pub diagnostics: Vec<ValidationDiagnostic>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventResolutionStatus {
    #[serde(rename = "resolved")]
    Resolved,
    #[serde(rename = "missing")]
    Missing,
    #[serde(rename = "ambiguous")]
    Ambiguous,
    #[serde(rename = "unsupported")]
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EventBindingResolution {
    pub control_id: String,
    pub event_name: String,
    pub handler_ref: String,
    pub status: String,
    pub candidate_count: u32,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FormResolveEventsRequest {
    pub project_id: String,
    pub relative_path: String,
    pub content: String,
    pub index_generation: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FormResolveEventsResult {
    pub index_generation: u32,
    pub bindings: Vec<EventBindingResolution>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowValidateRequest {
    pub project_id: String,
    pub relative_path: String,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowValidateResult {
    pub valid: bool,
    pub schema_version: u32,
    pub node_count: u32,
    pub edge_count: u32,
    pub diagnostics: Vec<ValidationDiagnostic>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SimulationStatus {
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "cancelled")]
    Cancelled,
    #[serde(rename = "stepLimitReached")]
    StepLimitReached,
    #[serde(rename = "unsupported")]
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SimulationMode {
    #[serde(rename = "mock-simulation")]
    MockSimulation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SimulationNodeOutcome {
    #[serde(rename = "ok")]
    Ok,
    #[serde(rename = "skipped")]
    Skipped,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "unsupported")]
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SimulationNodeTrace {
    pub step: u32,
    pub node_id: String,
    pub node_type: String,
    pub outcome: String,
    pub input_summary: String,
    pub output_summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowSimulateRequest {
    pub project_id: String,
    pub relative_path: String,
    pub content: String,
    pub max_steps: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowSimulateResult {
    pub mode: String,
    pub status: String,
    pub steps_executed: u32,
    pub truncated: bool,
    pub traces: Vec<SimulationNodeTrace>,
    pub diagnostics: Vec<ValidationDiagnostic>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordingProvenance {
    #[serde(rename = "mock")]
    Mock,
    #[serde(rename = "native")]
    Native,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordedActionStatus {
    #[serde(rename = "supported")]
    Supported,
    #[serde(rename = "unsupported")]
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecordedAction {
    pub id: String,
    pub action_type: String,
    pub target_kind: String,
    pub summary: String,
    pub provenance: String,
    pub status: String,
}

pub const VISUAL_TYPES: &[&str] = &[
    "ProjectId",
    "RelativePath",
    "Identifier",
    "DisplayLabel",
    "EventHandlerRef",
    "VisualSeverity",
    "ControlKind",
    "WorkflowNodeKind",
    "WorkflowPortType",
    "WorkflowVariableType",
    "ValidationDiagnostic",
    "FormValidateRequest",
    "FormValidateResult",
    "EventResolutionStatus",
    "EventBindingResolution",
    "FormResolveEventsRequest",
    "FormResolveEventsResult",
    "WorkflowValidateRequest",
    "WorkflowValidateResult",
    "SimulationStatus",
    "SimulationMode",
    "SimulationNodeOutcome",
    "SimulationNodeTrace",
    "WorkflowSimulateRequest",
    "WorkflowSimulateResult",
    "RecordingProvenance",
    "RecordedActionStatus",
    "RecordedAction",
];

pub fn is_known_visual_type(type_: &str) -> bool {
    VISUAL_TYPES.contains(&type_)
}

pub fn check_visual_value(type_: &str, value: &serde_json::Value) -> Result<(), &'static str> {
    match type_ {
        "ProjectId" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 64, "", ""))
            .map(drop),
        "RelativePath" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 260, "", ""))
            .map(drop),
        "Identifier" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 64, "", ""))
            .map(drop),
        "DisplayLabel" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 128, "", ""))
            .map(drop),
        "EventHandlerRef" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 256, "", ""))
            .map(drop),
        "VisualSeverity" => parse::<VisualSeverity>(value).map(drop),
        "ControlKind" => parse::<ControlKind>(value).map(drop),
        "WorkflowNodeKind" => parse::<WorkflowNodeKind>(value).map(drop),
        "WorkflowPortType" => parse::<WorkflowPortType>(value).map(drop),
        "WorkflowVariableType" => parse::<WorkflowVariableType>(value).map(drop),
        "ValidationDiagnostic" => {
            let parsed = object::<ValidationDiagnostic>(value)?;
            bounds_validation_diagnostic(&parsed)
        }
        "FormValidateRequest" => {
            let parsed = object::<FormValidateRequest>(value)?;
            bounds_form_validate_request(&parsed)
        }
        "FormValidateResult" => {
            let parsed = object::<FormValidateResult>(value)?;
            bounds_form_validate_result(&parsed)
        }
        "EventResolutionStatus" => parse::<EventResolutionStatus>(value).map(drop),
        "EventBindingResolution" => {
            let parsed = object::<EventBindingResolution>(value)?;
            bounds_event_binding_resolution(&parsed)
        }
        "FormResolveEventsRequest" => {
            let parsed = object::<FormResolveEventsRequest>(value)?;
            bounds_form_resolve_events_request(&parsed)
        }
        "FormResolveEventsResult" => {
            let parsed = object::<FormResolveEventsResult>(value)?;
            bounds_form_resolve_events_result(&parsed)
        }
        "WorkflowValidateRequest" => {
            let parsed = object::<WorkflowValidateRequest>(value)?;
            bounds_workflow_validate_request(&parsed)
        }
        "WorkflowValidateResult" => {
            let parsed = object::<WorkflowValidateResult>(value)?;
            bounds_workflow_validate_result(&parsed)
        }
        "SimulationStatus" => parse::<SimulationStatus>(value).map(drop),
        "SimulationMode" => parse::<SimulationMode>(value).map(drop),
        "SimulationNodeOutcome" => parse::<SimulationNodeOutcome>(value).map(drop),
        "SimulationNodeTrace" => {
            let parsed = object::<SimulationNodeTrace>(value)?;
            bounds_simulation_node_trace(&parsed)
        }
        "WorkflowSimulateRequest" => {
            let parsed = object::<WorkflowSimulateRequest>(value)?;
            bounds_workflow_simulate_request(&parsed)
        }
        "WorkflowSimulateResult" => {
            let parsed = object::<WorkflowSimulateResult>(value)?;
            bounds_workflow_simulate_result(&parsed)
        }
        "RecordingProvenance" => parse::<RecordingProvenance>(value).map(drop),
        "RecordedActionStatus" => parse::<RecordedActionStatus>(value).map(drop),
        "RecordedAction" => {
            let parsed = object::<RecordedAction>(value)?;
            bounds_recorded_action(&parsed)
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

fn bounds_validation_diagnostic(value: &ValidationDiagnostic) -> Result<(), &'static str> {
    bounded(&value.code, 1, 64)?;
    bounded(&value.target_id, 0, 64)?;
    bounded(&value.message, 1, 512)?;
    Ok(())
}

fn bounds_form_validate_request(value: &FormValidateRequest) -> Result<(), &'static str> {
    bounded(&value.project_id, 1, 64)?;
    bounded(&value.relative_path, 1, 260)?;
    bounded(&value.content, 1, 1048576)?;
    Ok(())
}

fn bounds_form_validate_result(value: &FormValidateResult) -> Result<(), &'static str> {
    bounded_u32(value.schema_version, 0, 65535)?;
    bounded_u32(value.control_count, 0, 256)?;
    bounded_u32(value.max_depth, 0, 64)?;
    for item in &value.diagnostics {
        bounds_validation_diagnostic(item)?;
    }
    Ok(())
}

fn bounds_event_binding_resolution(value: &EventBindingResolution) -> Result<(), &'static str> {
    bounded(&value.control_id, 1, 64)?;
    bounded(&value.event_name, 1, 64)?;
    bounded(&value.handler_ref, 1, 256)?;
    bounded_u32(value.candidate_count, 0, 256)?;
    bounded(&value.detail, 1, 256)?;
    Ok(())
}

fn bounds_form_resolve_events_request(
    value: &FormResolveEventsRequest,
) -> Result<(), &'static str> {
    bounded(&value.project_id, 1, 64)?;
    bounded(&value.relative_path, 1, 260)?;
    bounded(&value.content, 1, 1048576)?;
    Ok(())
}

fn bounds_form_resolve_events_result(value: &FormResolveEventsResult) -> Result<(), &'static str> {
    for item in &value.bindings {
        bounds_event_binding_resolution(item)?;
    }
    Ok(())
}

fn bounds_workflow_validate_request(value: &WorkflowValidateRequest) -> Result<(), &'static str> {
    bounded(&value.project_id, 1, 64)?;
    bounded(&value.relative_path, 1, 260)?;
    bounded(&value.content, 1, 1048576)?;
    Ok(())
}

fn bounds_workflow_validate_result(value: &WorkflowValidateResult) -> Result<(), &'static str> {
    bounded_u32(value.schema_version, 0, 65535)?;
    bounded_u32(value.node_count, 0, 256)?;
    bounded_u32(value.edge_count, 0, 512)?;
    for item in &value.diagnostics {
        bounds_validation_diagnostic(item)?;
    }
    Ok(())
}

fn bounds_simulation_node_trace(value: &SimulationNodeTrace) -> Result<(), &'static str> {
    bounded_u32(value.step, 1, 10000)?;
    bounded(&value.node_id, 1, 64)?;
    bounded(&value.input_summary, 0, 256)?;
    bounded(&value.output_summary, 0, 256)?;
    Ok(())
}

fn bounds_workflow_simulate_request(value: &WorkflowSimulateRequest) -> Result<(), &'static str> {
    bounded(&value.project_id, 1, 64)?;
    bounded(&value.relative_path, 1, 260)?;
    bounded(&value.content, 1, 1048576)?;
    bounded_u32(value.max_steps, 1, 10000)?;
    Ok(())
}

fn bounds_workflow_simulate_result(value: &WorkflowSimulateResult) -> Result<(), &'static str> {
    bounded_u32(value.steps_executed, 0, 10000)?;
    for item in &value.traces {
        bounds_simulation_node_trace(item)?;
    }
    for item in &value.diagnostics {
        bounds_validation_diagnostic(item)?;
    }
    Ok(())
}

fn bounds_recorded_action(value: &RecordedAction) -> Result<(), &'static str> {
    bounded(&value.id, 1, 64)?;
    bounded(&value.action_type, 1, 64)?;
    bounded(&value.target_kind, 1, 64)?;
    bounded(&value.summary, 1, 256)?;
    Ok(())
}
