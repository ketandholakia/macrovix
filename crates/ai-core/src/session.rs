//! One AI request from preview to finish (`T6-08`), as steps that each wait
//! for the operator. The services around it authorize the caller, supply the
//! current trust gates and persist the records.

use crate::adapter::ProviderAdapter;
use crate::budget::AiBudget;
use crate::context::{ContextBuilder, ContextError, OutboundPreview, Sensitivity};
use crate::envelope::{AiCompletionRequest, DeclaredToolCall};
use crate::error::AiProviderError;
use crate::proposals::{ProposalError, ProposalStore, Review};
use crate::redaction::{RedactingAdapter, Redactor};
use crate::studio_tools::StudioTools;
use crate::tools::{Advance, AgentRunner, AuditLog, Gates, StopReason};
use macrovix_platform_core::WorkspaceTrust;
use macrovix_protocol::ai::{AiDiffProposalStatus, AiMode, AiToolCall, ConsentDecision};
use macrovix_workbench::ProjectService;
use macrovix_workbench::git::GitDiff;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

/// Context files one request may name.
pub const MAX_CONTEXT_FILES: usize = 16;

pub type BoxedAdapter = Box<dyn ProviderAdapter + Send>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionError {
    Context(ContextError),
    Proposal(ProposalError),
    Provider(AiProviderError),
    /// The step does not match what the session is waiting for.
    WrongStep,
}

impl fmt::Display for SessionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Context(error) => error.fmt(formatter),
            Self::Proposal(error) => error.fmt(formatter),
            // Fixed literals the operator can act on.
            Self::Provider(
                error @ (AiProviderError::Transport(_) | AiProviderError::DeadlineExceeded),
            ) => formatter.write_str(error.reason()),
            Self::Provider(_) => formatter.write_str("The provider request failed."),
            Self::WrongStep => formatter.write_str("The AI session is not waiting for that."),
        }
    }
}

impl std::error::Error for SessionError {}

/// What the operator is asked or told next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Tool { call: AiToolCall, arguments: String },
    Diff(Box<Review>),
    Done(String),
}

#[derive(Debug, PartialEq, Eq)]
enum Phase {
    Consent,
    Tool(String),
    /// The decision is recorded and the call has not run yet.
    Decided,
    Proposal(String),
    Closed,
}

/// A registered root arrives canonicalized (`\\?\C:\...`), a form the path
/// containment check refuses. Only the drive-letter form is unwrapped.
fn plain_drive_root(project: ProjectService) -> ProjectService {
    let plain = project
        .workspace_root()
        .to_str()
        .and_then(|root| root.strip_prefix(r"\\?\"))
        .filter(|root| root.as_bytes().get(1) == Some(&b':'))
        .map(PathBuf::from);
    plain.map_or(project, ProjectService::new)
}

pub struct AiSession {
    id: String,
    request: AiCompletionRequest,
    adapter: RedactingAdapter<BoxedAdapter>,
    redactor: Redactor,
    project: ProjectService,
    metadata_directory: PathBuf,
    preview: Option<OutboundPreview>,
    pub(crate) runner: AgentRunner,
    budget: AiBudget,
    audit: AuditLog,
    proposals: ProposalStore,
    proposed: Option<String>,
    phase: Phase,
    stopped: Option<StopReason>,
    cancel: Arc<AtomicBool>,
    reported_audit: usize,
    reported_history: usize,
}

impl AiSession {
    /// Collects and redacts the context. Nothing reaches the adapter until
    /// [`Self::decide_context`] approves the returned preview.
    ///
    /// `adapter_redactor` and `redactor` hold the same secrets.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        id: &str,
        mode: AiMode,
        prompt: &str,
        files: &[String],
        diff: Option<&GitDiff>,
        adapter: BoxedAdapter,
        adapter_redactor: Redactor,
        redactor: Redactor,
        project: ProjectService,
        metadata_directory: PathBuf,
    ) -> Result<Self, SessionError> {
        if files.len() > MAX_CONTEXT_FILES {
            return Err(SessionError::Context(ContextError::PackFull));
        }
        if redactor.contains_secret(prompt) {
            return Err(SessionError::Provider(AiProviderError::SecretInRequest));
        }
        let pack_id = format!("ctx-{id}");
        let request = AiCompletionRequest::new(id, mode, prompt, Some(pack_id.clone()))
            .map_err(SessionError::Provider)?;
        let project = plain_drive_root(project);
        let preview = {
            let mut builder =
                ContextBuilder::new(id, &pack_id, &redactor).map_err(SessionError::Context)?;
            for file in files {
                builder
                    .add_project_file(project.workspace_root(), file, Sensitivity::Refuse)
                    .map_err(SessionError::Context)?;
            }
            if let Some(diff) = diff {
                builder.add_git_diff(diff).map_err(SessionError::Context)?;
            }
            builder.preview()
        };
        Ok(Self {
            id: id.to_string(),
            request,
            adapter: RedactingAdapter::new(adapter, adapter_redactor),
            redactor,
            project,
            metadata_directory,
            preview: Some(preview),
            runner: AgentRunner::default(),
            budget: AiBudget::default_offline(),
            audit: AuditLog::default(),
            proposals: ProposalStore::default(),
            proposed: None,
            phase: Phase::Consent,
            stopped: None,
            cancel: Arc::default(),
            reported_audit: 0,
            reported_history: 0,
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn preview(&self) -> Option<&OutboundPreview> {
        self.preview.as_ref()
    }

    /// Setting this stops the session at its next boundary. It can be set
    /// while a step is running.
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    pub fn is_closed(&self) -> bool {
        self.phase == Phase::Closed
    }

    /// `None` means the context was rejected and the session is over.
    pub fn decide_context(
        &mut self,
        digest: &str,
        decision: ConsentDecision,
        gates: Gates,
    ) -> Result<Option<Step>, SessionError> {
        // Checked before the preview is consumed, so a stale click keeps it.
        let matches = self.phase == Phase::Consent
            && self.preview.as_ref().is_some_and(|p| p.digest() == digest);
        if !matches {
            return Err(SessionError::WrongStep);
        }
        let preview = self.preview.take().ok_or(SessionError::WrongStep)?;
        match preview.decide(decision, digest) {
            Ok(approved) => {
                // Exactly what was previewed, and nothing read afterwards.
                self.request.context = approved.entries().to_vec();
                self.drive(gates).map(Some)
            }
            Err(ContextError::Rejected) => {
                self.phase = Phase::Closed;
                Ok(None)
            }
            Err(error) => Err(SessionError::Context(error)),
        }
    }

    /// Records the decision. Persist the records, then call [`Self::resume`].
    pub fn decide_tool(
        &mut self,
        tool_call_id: &str,
        decision: ConsentDecision,
    ) -> Result<(), SessionError> {
        if !matches!(&self.phase, Phase::Tool(waiting) if waiting == tool_call_id) {
            return Err(SessionError::WrongStep);
        }
        if let Err(stop) =
            self.runner
                .approve(decision, &self.request, &self.redactor, &mut self.audit)
        {
            self.stopped = Some(stop);
        }
        self.phase = Phase::Decided;
        Ok(())
    }

    /// Runs the approved call, then continues to the next step.
    pub fn resume(&mut self, gates: Gates, now: SystemTime) -> Result<Step, SessionError> {
        if self.phase != Phase::Decided {
            return Err(SessionError::WrongStep);
        }
        if self.stopped.is_none() {
            let mut host = StudioTools {
                project: &self.project,
                metadata_directory: &self.metadata_directory,
                proposals: &mut self.proposals,
                redactor: &self.redactor,
                session_id: &self.id,
                proposed: &mut self.proposed,
                gates,
                now,
            };
            if let Err(stop) = self.runner.dispatch(
                &self.request,
                &self.cancel,
                &mut host,
                &self.redactor,
                &mut self.audit,
            ) {
                self.stopped = Some(stop);
            }
        }
        self.drive(gates)
    }

    /// The first gate on a proposal. Rejecting it ends the session.
    pub fn decide_proposal(
        &mut self,
        proposal_id: &str,
        digest: &str,
        decision: ConsentDecision,
        now: SystemTime,
    ) -> Result<(), SessionError> {
        if !matches!(&self.phase, Phase::Proposal(waiting) if waiting == proposal_id) {
            return Err(SessionError::WrongStep);
        }
        self.proposals
            .decide(proposal_id, decision, digest, now)
            .map_err(SessionError::Proposal)?;
        if decision != ConsentDecision::Approved {
            self.phase = Phase::Closed;
        }
        Ok(())
    }

    /// The second gate: writes the approved proposal. Ends the session unless
    /// the proposal was not ready or the workspace is not trusted.
    pub fn apply(
        &mut self,
        proposal_id: &str,
        trust: WorkspaceTrust,
        now: SystemTime,
    ) -> Result<Step, SessionError> {
        if !matches!(&self.phase, Phase::Proposal(waiting) if waiting == proposal_id) {
            return Err(SessionError::WrongStep);
        }
        let outcome = self.proposals.apply(proposal_id, &self.project, trust, now);
        let still_open = matches!(
            self.proposals.status(proposal_id),
            Some(
                AiDiffProposalStatus::Proposed
                    | AiDiffProposalStatus::UnderReview
                    | AiDiffProposalStatus::Approved
            )
        );
        if !still_open {
            self.phase = Phase::Closed;
        }
        outcome.map_err(SessionError::Proposal)?;
        Ok(Step::Done("The approved change was written.".to_string()))
    }

    /// Tool-call records not yet handed out.
    pub fn new_tool_records(&mut self) -> Vec<AiToolCall> {
        let records = self.audit.records()[self.reported_audit..].to_vec();
        self.reported_audit += records.len();
        records
    }

    /// Proposal state changes not yet handed out, with the proposal as it was
    /// reviewed.
    pub fn new_proposal_records(&mut self) -> Vec<(Review, AiDiffProposalStatus)> {
        let records: Vec<_> = self.proposals.history()[self.reported_history..]
            .iter()
            .filter_map(|(id, status)| Some((self.proposals.review(id)?.clone(), *status)))
            .collect();
        self.reported_history = self.proposals.history().len();
        records
    }

    fn drive(&mut self, gates: Gates) -> Result<Step, SessionError> {
        let stop = match self.stopped.clone() {
            Some(stop) => stop,
            None => match self.runner.advance(
                &self.adapter,
                &self.redactor,
                &self.request,
                &mut self.budget,
                &self.cancel,
                gates,
                &mut self.audit,
            ) {
                Advance::Approval(call) => return Ok(self.ask(call)),
                Advance::Stopped(stop) => stop,
            },
        };
        if let Some(review) = self
            .proposed
            .as_deref()
            .and_then(|id| self.proposals.review(id))
        {
            let review = review.clone();
            self.phase = Phase::Proposal(review.proposal.proposal_id.clone());
            return Ok(Step::Diff(Box::new(review)));
        }
        self.phase = Phase::Closed;
        let failed;
        let note = match stop {
            StopReason::Finished => "",
            StopReason::Denied => "Stopped: a tool call was denied.",
            StopReason::ToolFailed(reason) => {
                failed = format!("Stopped: a tool failed. {reason}");
                &failed
            }
            StopReason::Cancelled => "Stopped: cancelled.",
            StopReason::TurnLimit => "Stopped: the step limit was reached.",
            StopReason::AuditFull => "Stopped: the audit log is full.",
            StopReason::Provider(error) => return Err(SessionError::Provider(error)),
        };
        let text = [self.runner.text(), note]
            .iter()
            .filter(|part| !part.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join("\n");
        Ok(Step::Done(text))
    }

    fn ask(&mut self, call: DeclaredToolCall) -> Step {
        self.phase = Phase::Tool(call.tool_call_id.clone());
        Step::Tool {
            call: AiToolCall {
                tool_call_id: call.tool_call_id,
                session_id: self.id.clone(),
                name: call.name_wire,
                status: "pendingApproval".to_string(),
                detail: String::new(),
            },
            arguments: call.arguments,
        }
    }
}
