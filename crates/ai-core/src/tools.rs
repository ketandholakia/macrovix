//! Deny-by-default tool policy, call audit and the bounded agent loop
//! (`T6-05`).
//!
//! A provider can only *ask* for a tool. Policy decides whether it may be
//! asked of the operator, the operator approves each call, and policy is
//! evaluated again before dispatch. Tool results are returned to the caller
//! and are not sent back to the provider: that would be outbound context and
//! needs its own consented pack.

use crate::adapter::ProviderAdapter;
use crate::budget::AiBudget;
use crate::envelope::{AiCompletionRequest, DeclaredToolCall};
use crate::error::AiProviderError;
use crate::redaction::{RedactingAdapter, Redactor};
use macrovix_platform_core::WorkspaceTrust;
use macrovix_protocol::ai::{AiMode, AiToolCall, AiToolCallStatus, AiToolName, ConsentDecision};
use macrovix_workbench::sha256_hex;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

/// Provider turns in one agent run.
pub const MAX_AGENT_TURNS: u32 = 8;
pub const MAX_AUDIT_RECORDS: usize = 1024;
/// Records one call can append: pending, approved, executing, final.
const RECORDS_PER_CALL: usize = 4;
/// Contract cap on `AiToolCall.detail`.
const MAX_DETAIL_CHARS: usize = 256;
const MAX_RESULT_BYTES: usize = 64 * 1024;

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
    pub result: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    /// The provider asked for no further tools.
    Finished,
    /// A call was refused by policy or rejected by the operator.
    Denied,
    ToolFailed,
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

/// Streams turns and brokers the calls they declare. One budget covers the
/// whole run. Takes a [`RedactingAdapter`] so redaction cannot be skipped.
pub fn run_agent_loop<A: ProviderAdapter>(
    adapter: &RedactingAdapter<A>,
    redactor: &Redactor,
    request: &AiCompletionRequest,
    budget: &mut AiBudget,
    cancel: &AtomicBool,
    host: &mut dyn ToolHost,
    audit: &mut AuditLog,
) -> AgentRun {
    let mut seen = HashSet::new();
    let mut run = AgentRun {
        stop: StopReason::TurnLimit,
        turns: 0,
        outcomes: Vec::new(),
    };
    while run.turns < MAX_AGENT_TURNS {
        let summary = match adapter.stream(request, budget, cancel, &mut |_| {}) {
            Ok(summary) => summary,
            Err(AiProviderError::Cancelled) => {
                run.stop = StopReason::Cancelled;
                return run;
            }
            Err(error) => {
                run.stop = StopReason::Provider(error);
                return run;
            }
        };
        run.turns += 1;
        if summary.declared_tool_calls.is_empty() {
            run.stop = StopReason::Finished;
            return run;
        }
        for call in &summary.declared_tool_calls {
            // Checked first: a call that could not be recorded must not run.
            if !audit.has_room() {
                run.stop = StopReason::AuditFull;
                return run;
            }
            let mut record = |status, detail: &str| {
                audit.append(&request.session_id, call, status, detail, redactor);
            };
            if cancel.load(Ordering::Relaxed) {
                run.stop = StopReason::Cancelled;
                return run;
            }
            // A replayed id could borrow an earlier approval in the records.
            let replayed = !seen.insert(call.tool_call_id.clone());
            let altered = !call.arguments.is_empty()
                && sha256_hex(call.arguments.as_bytes()) != call.arguments_digest;
            if replayed || altered {
                record(
                    AiToolCallStatus::Denied,
                    if replayed {
                        "tool call id was reused"
                    } else {
                        "arguments were altered"
                    },
                );
                run.stop = StopReason::Denied;
                return run;
            }
            if let Err(refusal) = decide(call.name, request.mode, host.gates()) {
                record(refusal.status(), refusal.reason());
                run.stop = StopReason::Denied;
                return run;
            }
            let digest = format!("digest={}", call.arguments_digest);
            record(AiToolCallStatus::PendingApproval, &digest);
            if host.approve(call) != ConsentDecision::Approved {
                record(AiToolCallStatus::Denied, "rejected by operator");
                run.stop = StopReason::Denied;
                return run;
            }
            record(AiToolCallStatus::Approved, &digest);
            // Trust or the build gate may have changed while the operator decided.
            if let Err(refusal) = decide(call.name, request.mode, host.gates()) {
                record(refusal.status(), refusal.reason());
                run.stop = StopReason::Denied;
                return run;
            }
            if cancel.load(Ordering::Relaxed) {
                record(AiToolCallStatus::Denied, "cancelled before dispatch");
                run.stop = StopReason::Cancelled;
                return run;
            }
            record(AiToolCallStatus::Executing, "");
            // Never retried: a failed call may have had an effect.
            match host.execute(call) {
                Ok(result) => {
                    let (mut result, _) = redactor.for_context(&result);
                    let mut end = result.len().min(MAX_RESULT_BYTES);
                    while !result.is_char_boundary(end) {
                        end -= 1;
                    }
                    result.truncate(end);
                    record(AiToolCallStatus::Completed, "");
                    run.outcomes.push(ToolOutcome {
                        tool_call_id: call.tool_call_id.clone(),
                        result,
                    });
                }
                Err(failure) => {
                    record(AiToolCallStatus::Failed, failure.0);
                    run.stop = StopReason::ToolFailed;
                    return run;
                }
            }
        }
    }
    run
}
