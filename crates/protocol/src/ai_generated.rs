// Generated from contracts/ai.schema.json; run pnpm generate:ai.

use serde::{Deserialize, Serialize};

pub const AI_PROTOCOL_MAJOR: u16 = 1;
pub const AI_PROTOCOL_MINOR: u16 = 0;

pub type AiIdentifier = String;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiMode {
    #[serde(rename = "ask")]
    Ask,
    #[serde(rename = "plan")]
    Plan,
    #[serde(rename = "edit")]
    Edit,
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "debug")]
    Debug,
    #[serde(rename = "review")]
    Review,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderKind {
    #[serde(rename = "mock")]
    Mock,
    #[serde(rename = "localEndpoint")]
    LocalEndpoint,
    #[serde(rename = "cloud")]
    Cloud,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiEgressState {
    #[serde(rename = "disabled")]
    Disabled,
    #[serde(rename = "localEndpointOnly")]
    LocalEndpointOnly,
    #[serde(rename = "cloudEnabled")]
    CloudEnabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiSessionState {
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "awaitingContextConsent")]
    AwaitingContextConsent,
    #[serde(rename = "streaming")]
    Streaming,
    #[serde(rename = "awaitingToolApproval")]
    AwaitingToolApproval,
    #[serde(rename = "awaitingDiffApproval")]
    AwaitingDiffApproval,
    #[serde(rename = "closed")]
    Closed,
    #[serde(rename = "error")]
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiSessionStartRequest {
    pub schema_version: u32,
    pub session_id: String,
    pub mode: String,
    pub provider_kind: String,
    pub project_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiSessionStatus {
    pub session_id: String,
    pub mode: String,
    pub provider_kind: String,
    pub egress_state: String,
    pub state: String,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContextProvenance {
    #[serde(rename = "projectFile")]
    ProjectFile,
    #[serde(rename = "diagnostics")]
    Diagnostics,
    #[serde(rename = "gitDiff")]
    GitDiff,
    #[serde(rename = "apiMetadata")]
    ApiMetadata,
    #[serde(rename = "editorSelection")]
    EditorSelection,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContextItem {
    pub source_path: String,
    pub provenance: String,
    pub redacted: bool,
    pub byte_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContextPack {
    pub context_pack_id: String,
    pub session_id: String,
    pub items: Vec<ContextItem>,
    pub total_bytes: u32,
    pub requires_consent: bool,
    pub truncated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConsentDecision {
    #[serde(rename = "approved")]
    Approved,
    #[serde(rename = "rejected")]
    Rejected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiToolName {
    #[serde(rename = "readSearch")]
    ReadSearch,
    #[serde(rename = "apiLookup")]
    ApiLookup,
    #[serde(rename = "inspectSelection")]
    InspectSelection,
    #[serde(rename = "proposePatch")]
    ProposePatch,
    #[serde(rename = "validateBuild")]
    ValidateBuild,
    #[serde(rename = "runMacro")]
    RunMacro,
    #[serde(rename = "terminal")]
    Terminal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiToolCallStatus {
    #[serde(rename = "pendingApproval")]
    PendingApproval,
    #[serde(rename = "approved")]
    Approved,
    #[serde(rename = "denied")]
    Denied,
    #[serde(rename = "executing")]
    Executing,
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "refusedUnsupported")]
    RefusedUnsupported,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiToolCall {
    pub tool_call_id: String,
    pub session_id: String,
    pub name: String,
    pub status: String,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiStreamEventKind {
    #[serde(rename = "textDelta")]
    TextDelta,
    #[serde(rename = "toolCall")]
    ToolCall,
    #[serde(rename = "structuredOutput")]
    StructuredOutput,
    #[serde(rename = "usage")]
    Usage,
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "error")]
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiStreamEvent {
    pub sequence: u32,
    pub session_id: String,
    pub kind: String,
    pub text_delta: String,
    pub tool_call_id: String,
    pub detail: String,
}

pub type RevisionToken = String;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiDiffProposalStatus {
    #[serde(rename = "proposed")]
    Proposed,
    #[serde(rename = "underReview")]
    UnderReview,
    #[serde(rename = "approved")]
    Approved,
    #[serde(rename = "rejected")]
    Rejected,
    #[serde(rename = "applied")]
    Applied,
    #[serde(rename = "expired")]
    Expired,
    #[serde(rename = "conflict")]
    Conflict,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiDiffHunk {
    pub start_line: u32,
    pub line_count: u32,
    pub replacement: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiDiffProposal {
    pub proposal_id: String,
    pub session_id: String,
    pub target_path: String,
    pub base_revision_token: String,
    pub hunks: Vec<AiDiffHunk>,
    pub summary: String,
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiContextFile {
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiContextPreviewRequest {
    pub schema_version: u32,
    pub project_id: String,
    pub mode: String,
    pub prompt: String,
    pub files: Vec<AiContextFile>,
    pub include_git_diff: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiContextDecisionRequest {
    pub session_id: String,
    pub digest: String,
    pub decision: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiToolDecisionRequest {
    pub session_id: String,
    pub tool_call_id: String,
    pub decision: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiProposalDecisionRequest {
    pub session_id: String,
    pub proposal_id: String,
    pub digest: String,
    pub decision: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiProposalApplyRequest {
    pub session_id: String,
    pub proposal_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiCancelRequest {
    pub session_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiContextEntry {
    pub item: ContextItem,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiContextStep {
    pub session_id: String,
    pub kind: String,
    pub digest: String,
    pub pack: ContextPack,
    pub entries: Vec<AiContextEntry>,
    pub destination: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiToolStep {
    pub session_id: String,
    pub kind: String,
    pub call: AiToolCall,
    pub arguments: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiDiffStep {
    pub session_id: String,
    pub kind: String,
    pub proposal: AiDiffProposal,
    pub before: String,
    pub after: String,
    pub digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiDoneStep {
    pub session_id: String,
    pub kind: String,
    pub text: String,
    pub simulated: bool,
    pub model: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiModelSettings {
    pub enabled: bool,
    pub endpoint: String,
    pub model: String,
}

pub const AI_TYPES: &[&str] = &[
    "AiIdentifier",
    "AiMode",
    "ProviderKind",
    "AiEgressState",
    "AiSessionState",
    "AiSessionStartRequest",
    "AiSessionStatus",
    "ContextProvenance",
    "ContextItem",
    "ContextPack",
    "ConsentDecision",
    "AiToolName",
    "AiToolCallStatus",
    "AiToolCall",
    "AiStreamEventKind",
    "AiStreamEvent",
    "RevisionToken",
    "AiDiffProposalStatus",
    "AiDiffHunk",
    "AiDiffProposal",
    "AiContextFile",
    "AiContextPreviewRequest",
    "AiContextDecisionRequest",
    "AiToolDecisionRequest",
    "AiProposalDecisionRequest",
    "AiProposalApplyRequest",
    "AiCancelRequest",
    "AiContextEntry",
    "AiContextStep",
    "AiToolStep",
    "AiDiffStep",
    "AiDoneStep",
    "AiModelSettings",
];

pub fn is_known_ai_type(type_: &str) -> bool {
    AI_TYPES.contains(&type_)
}

pub fn check_ai_value(type_: &str, value: &serde_json::Value) -> Result<(), &'static str> {
    match type_ {
        "AiIdentifier" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 64, "", ""))
            .map(drop),
        "AiMode" => parse::<AiMode>(value).map(drop),
        "ProviderKind" => parse::<ProviderKind>(value).map(drop),
        "AiEgressState" => parse::<AiEgressState>(value).map(drop),
        "AiSessionState" => parse::<AiSessionState>(value).map(drop),
        "AiSessionStartRequest" => {
            let parsed = object::<AiSessionStartRequest>(value)?;
            bounds_ai_session_start_request(&parsed)
        }
        "AiSessionStatus" => {
            let parsed = object::<AiSessionStatus>(value)?;
            bounds_ai_session_status(&parsed)
        }
        "ContextProvenance" => parse::<ContextProvenance>(value).map(drop),
        "ContextItem" => {
            let parsed = object::<ContextItem>(value)?;
            bounds_context_item(&parsed)
        }
        "ContextPack" => {
            let parsed = object::<ContextPack>(value)?;
            bounds_context_pack(&parsed)
        }
        "ConsentDecision" => parse::<ConsentDecision>(value).map(drop),
        "AiToolName" => parse::<AiToolName>(value).map(drop),
        "AiToolCallStatus" => parse::<AiToolCallStatus>(value).map(drop),
        "AiToolCall" => {
            let parsed = object::<AiToolCall>(value)?;
            bounds_ai_tool_call(&parsed)
        }
        "AiStreamEventKind" => parse::<AiStreamEventKind>(value).map(drop),
        "AiStreamEvent" => {
            let parsed = object::<AiStreamEvent>(value)?;
            bounds_ai_stream_event(&parsed)
        }
        "RevisionToken" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 71, 71, "mvxrev-", "0123456789abcdef"))
            .map(drop),
        "AiDiffProposalStatus" => parse::<AiDiffProposalStatus>(value).map(drop),
        "AiDiffHunk" => {
            let parsed = object::<AiDiffHunk>(value)?;
            bounds_ai_diff_hunk(&parsed)
        }
        "AiDiffProposal" => {
            let parsed = object::<AiDiffProposal>(value)?;
            bounds_ai_diff_proposal(&parsed)
        }
        "AiContextFile" => {
            let parsed = object::<AiContextFile>(value)?;
            bounds_ai_context_file(&parsed)
        }
        "AiContextPreviewRequest" => {
            let parsed = object::<AiContextPreviewRequest>(value)?;
            bounds_ai_context_preview_request(&parsed)
        }
        "AiContextDecisionRequest" => {
            let parsed = object::<AiContextDecisionRequest>(value)?;
            bounds_ai_context_decision_request(&parsed)
        }
        "AiToolDecisionRequest" => {
            let parsed = object::<AiToolDecisionRequest>(value)?;
            bounds_ai_tool_decision_request(&parsed)
        }
        "AiProposalDecisionRequest" => {
            let parsed = object::<AiProposalDecisionRequest>(value)?;
            bounds_ai_proposal_decision_request(&parsed)
        }
        "AiProposalApplyRequest" => {
            let parsed = object::<AiProposalApplyRequest>(value)?;
            bounds_ai_proposal_apply_request(&parsed)
        }
        "AiCancelRequest" => {
            let parsed = object::<AiCancelRequest>(value)?;
            bounds_ai_cancel_request(&parsed)
        }
        "AiContextEntry" => {
            let parsed = object::<AiContextEntry>(value)?;
            bounds_ai_context_entry(&parsed)
        }
        "AiContextStep" => {
            let parsed = object::<AiContextStep>(value)?;
            bounds_ai_context_step(&parsed)
        }
        "AiToolStep" => {
            let parsed = object::<AiToolStep>(value)?;
            bounds_ai_tool_step(&parsed)
        }
        "AiDiffStep" => {
            let parsed = object::<AiDiffStep>(value)?;
            bounds_ai_diff_step(&parsed)
        }
        "AiDoneStep" => {
            let parsed = object::<AiDoneStep>(value)?;
            bounds_ai_done_step(&parsed)
        }
        "AiModelSettings" => {
            let parsed = object::<AiModelSettings>(value)?;
            bounds_ai_model_settings(&parsed)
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

fn bounds_ai_session_start_request(value: &AiSessionStartRequest) -> Result<(), &'static str> {
    bounded_u32(value.schema_version, 1, 1)?;
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.project_id, 0, 64)?;
    Ok(())
}

fn bounds_ai_session_status(value: &AiSessionStatus) -> Result<(), &'static str> {
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.message, 0, 256)?;
    Ok(())
}

fn bounds_context_item(value: &ContextItem) -> Result<(), &'static str> {
    bounded(&value.source_path, 0, 260)?;
    bounded_u32(value.byte_count, 0, 1048576)?;
    Ok(())
}

fn bounds_context_pack(value: &ContextPack) -> Result<(), &'static str> {
    bounded(&value.context_pack_id, 1, 64)?;
    bounded(&value.session_id, 1, 64)?;
    for item in &value.items {
        bounds_context_item(item)?;
    }
    bounded_u32(value.total_bytes, 0, 16777216)?;
    Ok(())
}

fn bounds_ai_tool_call(value: &AiToolCall) -> Result<(), &'static str> {
    bounded(&value.tool_call_id, 1, 64)?;
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.detail, 0, 256)?;
    Ok(())
}

fn bounds_ai_stream_event(value: &AiStreamEvent) -> Result<(), &'static str> {
    bounded_u32(value.sequence, 1, 100000)?;
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.text_delta, 0, 1024)?;
    bounded(&value.tool_call_id, 0, 64)?;
    bounded(&value.detail, 0, 256)?;
    Ok(())
}

fn bounds_ai_diff_hunk(value: &AiDiffHunk) -> Result<(), &'static str> {
    bounded_u32(value.start_line, 1, 1000000)?;
    bounded_u32(value.line_count, 0, 10000)?;
    bounded(&value.replacement, 0, 8192)?;
    Ok(())
}

fn bounds_ai_diff_proposal(value: &AiDiffProposal) -> Result<(), &'static str> {
    bounded(&value.proposal_id, 1, 64)?;
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.target_path, 1, 260)?;
    shaped(
        &value.base_revision_token,
        71,
        71,
        "mvxrev-",
        "0123456789abcdef",
    )?;
    for item in &value.hunks {
        bounds_ai_diff_hunk(item)?;
    }
    bounded(&value.summary, 1, 512)?;
    Ok(())
}

fn bounds_ai_context_file(value: &AiContextFile) -> Result<(), &'static str> {
    bounded(&value.path, 1, 260)?;
    Ok(())
}

fn bounds_ai_context_preview_request(value: &AiContextPreviewRequest) -> Result<(), &'static str> {
    bounded_u32(value.schema_version, 1, 1)?;
    bounded(&value.project_id, 1, 64)?;
    bounded(&value.prompt, 1, 16384)?;
    for item in &value.files {
        bounds_ai_context_file(item)?;
    }
    Ok(())
}

fn bounds_ai_context_decision_request(
    value: &AiContextDecisionRequest,
) -> Result<(), &'static str> {
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.digest, 64, 64)?;
    Ok(())
}

fn bounds_ai_tool_decision_request(value: &AiToolDecisionRequest) -> Result<(), &'static str> {
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.tool_call_id, 1, 64)?;
    Ok(())
}

fn bounds_ai_proposal_decision_request(
    value: &AiProposalDecisionRequest,
) -> Result<(), &'static str> {
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.proposal_id, 1, 64)?;
    bounded(&value.digest, 64, 64)?;
    Ok(())
}

fn bounds_ai_proposal_apply_request(value: &AiProposalApplyRequest) -> Result<(), &'static str> {
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.proposal_id, 1, 64)?;
    Ok(())
}

fn bounds_ai_cancel_request(value: &AiCancelRequest) -> Result<(), &'static str> {
    bounded(&value.session_id, 0, 64)?;
    Ok(())
}

fn bounds_ai_context_entry(value: &AiContextEntry) -> Result<(), &'static str> {
    bounds_context_item(&value.item)?;
    bounded(&value.content, 0, 65536)?;
    Ok(())
}

fn bounds_ai_context_step(value: &AiContextStep) -> Result<(), &'static str> {
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.kind, 1, 16)?;
    bounded(&value.digest, 64, 64)?;
    bounds_context_pack(&value.pack)?;
    for item in &value.entries {
        bounds_ai_context_entry(item)?;
    }
    bounded(&value.destination, 0, 400)?;
    Ok(())
}

fn bounds_ai_tool_step(value: &AiToolStep) -> Result<(), &'static str> {
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.kind, 1, 16)?;
    bounds_ai_tool_call(&value.call)?;
    bounded(&value.arguments, 0, 2048)?;
    Ok(())
}

fn bounds_ai_diff_step(value: &AiDiffStep) -> Result<(), &'static str> {
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.kind, 1, 16)?;
    bounds_ai_diff_proposal(&value.proposal)?;
    bounded(&value.before, 0, 1048576)?;
    bounded(&value.after, 0, 1048576)?;
    bounded(&value.digest, 64, 64)?;
    Ok(())
}

fn bounds_ai_done_step(value: &AiDoneStep) -> Result<(), &'static str> {
    bounded(&value.session_id, 1, 64)?;
    bounded(&value.kind, 1, 16)?;
    bounded(&value.text, 0, 65536)?;
    bounded(&value.model, 0, 128)?;
    Ok(())
}

fn bounds_ai_model_settings(value: &AiModelSettings) -> Result<(), &'static str> {
    bounded(&value.endpoint, 0, 256)?;
    bounded(&value.model, 0, 128)?;
    Ok(())
}
