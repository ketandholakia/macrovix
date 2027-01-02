//! Deny-by-default tool policy, call audit and the bounded agent loop
//! (`T6-05`).
//!
//! A provider can only *ask* for a tool. Policy decides whether it may be
//! asked of the operator, the operator approves each call, and policy is
//! evaluated again before dispatch. The redacted result of an allowed call
//! goes back to the provider on the next turn, within a size limit.

use crate::adapter::ProviderAdapter;
use crate::budget::AiBudget;
use crate::envelope::{
    AiCompletionRequest, DeclaredToolCall, MAX_TOOL_EXCHANGE_BYTES, ToolExchange,
};
use crate::error::AiProviderError;
use crate::redaction::{RedactingAdapter, Redactor};
use macrovix_platform_core::WorkspaceTrust;
use macrovix_protocol::ai::{AiMode, AiToolCall, AiToolCallStatus, AiToolName, ConsentDecision};
use macrovix_workbench::sha256_hex;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};

/// Provider turns in one agent run.
pub const MAX_AGENT_TURNS: u32 = 8;
pub const MAX_AUDIT_RECORDS: usize = 1024;
/// Records one call can append: pending, approved, executing, final.
const RECORDS_PER_CALL: usize = 4;
/// Contract cap on `AiToolCall.detail`.
const MAX_DETAIL_CHARS: usize = 256;
const MAX_RESULT_BYTES: usize = 64 * 1024;
const MAX_TEXT_BYTES: usize = 64 * 1024;

/// Current policy inputs, read again at every decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gates {
    pub trust: WorkspaceTrust,
    /// The existing controlled-build gate and its consent.
    pub build_open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Native execution and shells are not available in Phase 6.
    Unsupported,
    Untrusted,
    ModeForbids,
    BuildGateClosed,
}

impl Refusal {
    fn status(self) -> AiToolCallStatus {
        match self {
            Self::Unsupported => AiToolCallStatus::RefusedUnsupported,
            _ => AiToolCallStatus::Denied,
        }
    }

    fn reason(self) -> &'static str {
        match self {
            Self::Unsupported => "tool is not supported",
            Self::Untrusted => "workspace is not trusted",
            Self::ModeForbids => "mode does not allow this tool",
            Self::BuildGateClosed => "controlled build gate is closed",
        }
    }
}

/// The allowlist. Everything not listed as permitted is refused.
pub fn decide(tool: AiToolName, mode: AiMode, gates: Gates) -> Result<(), Refusal> {
    use AiToolName as Tool;
    let mode_allows = match tool {
        Tool::RunMacro | Tool::Terminal => return Err(Refusal::Unsupported),
        Tool::ReadSearch | Tool::ApiLookup | Tool::InspectSelection => mode != AiMode::Ask,
        Tool::ProposePatch => matches!(mode, AiMode::Edit | AiMode::Agent),
        Tool::ValidateBuild => mode == AiMode::Agent,
    };
    if gates.trust != WorkspaceTrust::Trusted {
        Err(Refusal::Untrusted)
    } else if !mode_allows {
        Err(Refusal::ModeForbids)
    } else if tool == Tool::ValidateBuild && !gates.build_open {
        Err(Refusal::BuildGateClosed)
    } else {
        Ok(())
    }
}

/// A fixed failure reason from a tool; free text would reach the audit log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolFailure(pub &'static str);

/// What the services around this crate provide. There is no production
/// implementation yet.
pub trait ToolHost {
    fn gates(&mut self) -> Gates;
    /// Asked once per call; `call` carries the exact arguments to be run.
    fn approve(&mut self, call: &DeclaredToolCall) -> ConsentDecision;
    /// Runs an approved call. `proposePatch` must only record a proposal.
    fn execute(&mut self, call: &DeclaredToolCall) -> Result<String, ToolFailure>;
}

/// Append-only, bounded record of every call state change.
#[derive(Debug, Default)]
pub struct AuditLog {
    records: Vec<AiToolCall>,
}

impl AuditLog {
    pub fn records(&self) -> &[AiToolCall] {
        &self.records
    }

    fn has_room(&self) -> bool {
        self.records.len() + RECORDS_PER_CALL <= MAX_AUDIT_RECORDS
    }

    fn append(
        &mut self,
        session_id: &str,
        call: &DeclaredToolCall,
        status: AiToolCallStatus,
        detail: &str,
        redactor: &Redactor,
    ) {
        self.records.push(AiToolCall {
            tool_call_id: call.tool_call_id.clone(),
            session_id: session_id.to_string(),
            name: call.name_wire.clone(),
            status: serde_json::to_value(status)
                .ok()
                .and_then(|value| value.as_str().map(str::to_string))
                .unwrap_or_default(),
            detail: redactor
                .for_audit(detail)
                .chars()
                .take(MAX_DETAIL_CHARS)
                .collect(),
        });
    }
}

/// A completed call. The result is untrusted data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutcome {
    pub tool_call_id: String,
    pub name_wire: String,
    pub arguments: String,
    pub result: String,
}

const CUT_MARK: &str = "\n[truncated]";

fn cut(text: &str, limit: usize) -> &str {
    let mut end = text.len().min(limit);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Completed calls in order, sharing one byte allowance.
fn exchanges(outcomes: &[ToolOutcome]) -> Vec<ToolExchange> {
    let mut room = MAX_TOOL_EXCHANGE_BYTES;
    outcomes
        .iter()
        .map(|outcome| {
            let mut result = cut(&outcome.result, room).to_string();
            room -= result.len();
            if result.len() < outcome.result.len() {
                result.push_str(CUT_MARK);
            }
            ToolExchange {
                tool_call_id: outcome.tool_call_id.clone(),
                name_wire: outcome.name_wire.clone(),
                arguments: outcome.arguments.clone(),
                result,
            }
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    /// The provider asked for no further tools.
    Finished,
    /// A call was refused by policy or rejected by the operator.
    Denied,
    /// Holds the tool's fixed reason.
    ToolFailed(&'static str),
    Cancelled,
    TurnLimit,
    AuditFull,
    Provider(AiProviderError),
}

#[derive(Debug)]
pub struct AgentRun {
    pub stop: StopReason,
    pub turns: u32,
    pub outcomes: Vec<ToolOutcome>,
}

/// Where a run paused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Advance {
    /// The operator must decide this call, then [`AgentRunner::approve`].
    Approval(DeclaredToolCall),
    Stopped(StopReason),
}

/// The agent loop as steps, so a decision can arrive in a later request:
/// `advance`, then `approve`, then `dispatch`, then `advance` again.
#[derive(Debug, Default)]
pub struct AgentRunner {
    queue: VecDeque<DeclaredToolCall>,
    seen: HashSet<String>,
    awaiting: Option<DeclaredToolCall>,
    approved: Option<DeclaredToolCall>,
    text: String,
    pub turns: u32,
    pub outcomes: Vec<ToolOutcome>,
}

impl AgentRunner {
    /// Text the provider streamed so far. Untrusted.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Runs until a call needs approval or the run ends. One budget covers the
    /// whole run; the adapter type means redaction cannot be skipped.
    #[allow(clippy::too_many_arguments)]
    pub fn advance<A: ProviderAdapter>(
        &mut self,
        adapter: &RedactingAdapter<A>,
        redactor: &Redactor,
        request: &AiCompletionRequest,
        budget: &mut AiBudget,
        cancel: &AtomicBool,
        gates: Gates,
        audit: &mut AuditLog,
    ) -> Advance {
        if self.awaiting.is_some() || self.approved.is_some() {
            return Advance::Stopped(StopReason::Denied);
        }
        loop {
            if let Some(call) = self.queue.pop_front() {
                // Checked first: a call that could not be recorded must not run.
                if !audit.has_room() {
                    return Advance::Stopped(StopReason::AuditFull);
                }
                if cancel.load(Ordering::Relaxed) {
                    return Advance::Stopped(StopReason::Cancelled);
                }
                let mut record = |status, detail: &str| {
                    audit.append(&request.session_id, &call, status, detail, redactor);
                };
                // A replayed id could borrow an earlier approval in the records.
                let replayed = !self.seen.insert(call.tool_call_id.clone());
                let altered = !call.arguments.is_empty()
                    && sha256_hex(call.arguments.as_bytes()) != call.arguments_digest;
                if replayed || altered {
                    let reason = if replayed {
                        "tool call id was reused"
                    } else {
                        "arguments were altered"
                    };
                    record(AiToolCallStatus::Denied, reason);
                    return Advance::Stopped(StopReason::Denied);
                }
                if let Err(refusal) = decide(call.name, request.mode, gates) {
                    record(refusal.status(), refusal.reason());
                    return Advance::Stopped(StopReason::Denied);
                }
                record(
                    AiToolCallStatus::PendingApproval,
                    &format!("digest={}", call.arguments_digest),
                );
                self.awaiting = Some(call.clone());
                return Advance::Approval(call);
            }
            if self.turns >= MAX_AGENT_TURNS {
                return Advance::Stopped(StopReason::TurnLimit);
            }
            let mut turn = request.clone();
            turn.tool_exchanges = exchanges(&self.outcomes);
            let text = &mut self.text;
            let streamed = adapter.stream(&turn, budget, cancel, &mut |event| {
                if text.len() + event.text_delta.len() <= MAX_TEXT_BYTES {
                    text.push_str(&event.text_delta);
                }
            });
            let summary = match streamed {
                Ok(summary) => summary,
                Err(AiProviderError::Cancelled) => {
                    return Advance::Stopped(StopReason::Cancelled);
                }
                Err(error) => return Advance::Stopped(StopReason::Provider(error)),
            };
            self.turns += 1;
            if summary.declared_tool_calls.is_empty() {
                return Advance::Stopped(StopReason::Finished);
            }
            self.queue.extend(summary.declared_tool_calls);
        }
    }

    /// Records the operator's decision on the call `advance` returned.
    pub fn approve(
        &mut self,
        decision: ConsentDecision,
        request: &AiCompletionRequest,
        redactor: &Redactor,
        audit: &mut AuditLog,
    ) -> Result<(), StopReason> {
        let call = self.awaiting.take().ok_or(StopReason::Denied)?;
        if decision != ConsentDecision::Approved {
            audit.append(
                &request.session_id,
                &call,
                AiToolCallStatus::Denied,
                "rejected by operator",
                redactor,
            );
            return Err(StopReason::Denied);
        }
        let digest = format!("digest={}", call.arguments_digest);
        audit.append(
            &request.session_id,
            &call,
            AiToolCallStatus::Approved,
            &digest,
            redactor,
        );
        self.approved = Some(call);
        Ok(())
    }

    /// Runs the approved call once.
    pub fn dispatch(
        &mut self,
        request: &AiCompletionRequest,
        cancel: &AtomicBool,
        host: &mut dyn ToolHost,
        redactor: &Redactor,
        audit: &mut AuditLog,
    ) -> Result<(), StopReason> {
        let call = self.approved.take().ok_or(StopReason::Denied)?;
        let mut record = |status, detail: &str| {
            audit.append(&request.session_id, &call, status, detail, redactor);
        };
        // Trust or the build gate may have changed while the operator decided.
        if let Err(refusal) = decide(call.name, request.mode, host.gates()) {
            record(refusal.status(), refusal.reason());
            return Err(StopReason::Denied);
        }
        if cancel.load(Ordering::Relaxed) {
            record(AiToolCallStatus::Denied, "cancelled before dispatch");
            return Err(StopReason::Cancelled);
        }
        record(AiToolCallStatus::Executing, "");
        // Never retried: a failed call may have had an effect.
        match host.execute(&call) {
            Ok(result) => {
                let (mut result, _) = redactor.for_context(&result);
                let mut end = result.len().min(MAX_RESULT_BYTES);
                while !result.is_char_boundary(end) {
                    end -= 1;
                }
                result.truncate(end);
                record(AiToolCallStatus::Completed, "");
                self.outcomes.push(ToolOutcome {
                    tool_call_id: call.tool_call_id.clone(),
                    name_wire: call.name_wire.clone(),
                    arguments: call.arguments.clone(),
                    result,
                });
                Ok(())
            }
            Err(failure) => {
                record(AiToolCallStatus::Failed, failure.0);
                Err(StopReason::ToolFailed(failure.0))
            }
        }
    }
}

/// Runs a whole agent run when the host can answer at once.
pub fn run_agent_loop<A: ProviderAdapter>(
    adapter: &RedactingAdapter<A>,
    redactor: &Redactor,
    request: &AiCompletionRequest,
    budget: &mut AiBudget,
    cancel: &AtomicBool,
    host: &mut dyn ToolHost,
    audit: &mut AuditLog,
) -> AgentRun {
    let mut runner = AgentRunner::default();
    let stop = loop {
        let gates = host.gates();
        match runner.advance(adapter, redactor, request, budget, cancel, gates, audit) {
            Advance::Stopped(stop) => break stop,
            Advance::Approval(call) => {
                let decision = host.approve(&call);
                let step = runner
                    .approve(decision, request, redactor, audit)
                    .and_then(|()| runner.dispatch(request, cancel, host, redactor, audit));
                if let Err(stop) = step {
                    break stop;
                }
            }
        }
    };
    AgentRun {
        stop,
        turns: runner.turns,
        outcomes: runner.outcomes,
    }
}
