//! AI diff proposals (`T6-06`): propose, review, apply.
//!
//! A proposal is bound to the revision of the file it was made against. The
//! operator approves exactly the before and after text they saw, and the only
//! write is `ProjectService::save_document`, which re-checks that revision.

use crate::context::{is_sensitive_path, valid_relative};
use crate::redaction::{MARK, Redactor};
use macrovix_platform_core::WorkspaceTrust;
use macrovix_protocol::ai::{
    AiDiffHunk, AiDiffProposal, AiDiffProposalStatus, ConsentDecision, check_ai_value,
};
use macrovix_security::contained_existing_path;
use macrovix_workbench::{ProjectService, revision_token_from_bytes, sha256_hex};
use serde::Deserialize;
use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// Plain source and text only. Forms, project files and binaries are left to
/// the operator, since their edits can corrupt data or run code at build time.
pub const PATCHABLE_EXTENSIONS: [&str; 5] = ["bas", "cls", "cs", "md", "txt"];
pub const MAX_PATCH_FILE_BYTES: usize = 1024 * 1024;
pub const MAX_PROPOSALS: usize = 32;
pub const PROPOSAL_LIFETIME: Duration = Duration::from_secs(30 * 60);
const BOM: char = '\u{feff}';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalError {
    /// Arguments or fields outside the contract.
    Invalid,
    InvalidPath,
    NotPatchable,
    /// Replacement holds a secret or a redaction marker.
    UnsafeContent,
    InvalidHunks,
    NoChange,
    /// The file is not at the revision the proposal was made against.
    Conflict,
    TooMany,
    UnknownProposal,
    /// The review shown is not this proposal.
    ReviewMismatch,
    /// Not in a state that allows the step.
    WrongState,
    Expired,
    Untrusted,
    WriteFailed,
}

impl ProposalError {
    /// Fixed text, safe to show and to record: it never holds file content.
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Invalid => "The proposal is not well formed.",
            Self::InvalidPath => "Target is not an existing file inside the workspace.",
            Self::NotPatchable => "This kind of file cannot be patched by AI.",
            Self::UnsafeContent => "The replacement contains a secret or redacted text.",
            Self::InvalidHunks => "Hunks overlap or fall outside the file.",
            Self::NoChange => "The proposal changes nothing.",
            Self::Conflict => "The file changed since the proposal was made.",
            Self::TooMany => "Too many proposals in this session.",
            Self::UnknownProposal => "Unknown proposal.",
            Self::ReviewMismatch => "The proposal differs from the one reviewed.",
            Self::WrongState => "The proposal is not ready for this step.",
            Self::Expired => "The proposal expired.",
            Self::Untrusted => "The workspace is not trusted.",
            Self::WriteFailed => "The file could not be written.",
        }
    }
}

impl fmt::Display for ProposalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.reason())
    }
}

impl std::error::Error for ProposalError {}

/// The arguments of a `proposePatch` call.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PatchRequest {
    pub target_path: String,
    pub base_revision_token: String,
    pub hunks: Vec<AiDiffHunk>,
    pub summary: String,
}

impl PatchRequest {
    pub fn from_arguments(arguments: &str) -> Result<Self, ProposalError> {
        serde_json::from_str(arguments).map_err(|_| ProposalError::Invalid)
    }
}

/// What the diff view shows. `digest` identifies it when approving.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub proposal: AiDiffProposal,
    pub before: String,
    pub after: String,
    pub digest: String,
}

#[derive(Debug)]
struct Entry {
    review: Review,
    status: AiDiffProposalStatus,
    created: SystemTime,
}

/// Proposals of one workspace, held in memory.
#[derive(Debug, Default)]
pub struct ProposalStore {
    entries: HashMap<String, Entry>,
    history: Vec<(String, AiDiffProposalStatus)>,
}

impl ProposalStore {
    /// Every state change, oldest first. Ids and states only.
    pub fn history(&self) -> &[(String, AiDiffProposalStatus)] {
        &self.history
    }

    pub fn review(&self, proposal_id: &str) -> Option<&Review> {
        self.entries.get(proposal_id).map(|entry| &entry.review)
    }

    pub fn status(&self, proposal_id: &str) -> Option<AiDiffProposalStatus> {
        self.entries.get(proposal_id).map(|entry| entry.status)
    }

    pub fn propose(
        &mut self,
        project: &ProjectService,
        session_id: &str,
        proposal_id: &str,
        request: PatchRequest,
        redactor: &Redactor,
        now: SystemTime,
    ) -> Result<Review, ProposalError> {
        // Ids are never reused, so an approval cannot move to other content.
        if self.entries.contains_key(proposal_id) {
            return Err(ProposalError::Invalid);
        }
        if self.entries.len() >= MAX_PROPOSALS {
            return Err(ProposalError::TooMany);
        }
        let proposal = AiDiffProposal {
            proposal_id: proposal_id.to_string(),
            session_id: session_id.to_string(),
            target_path: request.target_path,
            base_revision_token: request.base_revision_token,
            hunks: request.hunks,
            summary: request.summary,
            status: wire(AiDiffProposalStatus::Proposed),
        };
        let value = serde_json::to_value(&proposal).map_err(|_| ProposalError::Invalid)?;
        check_ai_value("AiDiffProposal", &value).map_err(|_| ProposalError::Invalid)?;
        let unsafe_text = |text: &str| redactor.contains_secret(text) || text.contains(MARK);
        if proposal.hunks.iter().any(|h| unsafe_text(&h.replacement))
            || unsafe_text(&proposal.summary)
        {
            return Err(ProposalError::UnsafeContent);
        }
        let bytes = read_target(project, &proposal.target_path)?;
        if revision_token_from_bytes(&bytes) != proposal.base_revision_token {
            return Err(ProposalError::Conflict);
        }
        let before = String::from_utf8(bytes).map_err(|_| ProposalError::NotPatchable)?;
        if before.contains('\0') {
            return Err(ProposalError::NotPatchable);
        }
        let after = apply_hunks(&before, &proposal.hunks)?;
        if after == before {
            return Err(ProposalError::NoChange);
        }
        if after.len() > MAX_PATCH_FILE_BYTES {
            return Err(ProposalError::NotPatchable);
        }
        let digest = sha256_hex(
            format!(
                "{}\n{}\n{}\n{}",
                proposal.proposal_id,
                proposal.target_path,
                proposal.base_revision_token,
                revision_token_from_bytes(after.as_bytes()),
            )
            .as_bytes(),
        );
        let review = Review {
            proposal,
            before,
            after,
            digest,
        };
        self.entries.insert(
            proposal_id.to_string(),
            Entry {
                review: review.clone(),
                status: AiDiffProposalStatus::Proposed,
                created: now,
            },
        );
        self.record(proposal_id, AiDiffProposalStatus::Proposed);
        Ok(review)
    }

    /// The first gate: the operator's decision on what they were shown.
    pub fn decide(
        &mut self,
        proposal_id: &str,
        decision: ConsentDecision,
        shown_digest: &str,
        now: SystemTime,
    ) -> Result<(), ProposalError> {
        let entry = self.live(proposal_id, AiDiffProposalStatus::Proposed, now)?;
        if entry.review.digest != shown_digest {
            return Err(ProposalError::ReviewMismatch);
        }
        let status = match decision {
            ConsentDecision::Approved => AiDiffProposalStatus::Approved,
            ConsentDecision::Rejected => AiDiffProposalStatus::Rejected,
        };
        self.set(proposal_id, status);
        Ok(())
    }

    /// The second gate: an explicit apply of an approved proposal. Returns the
    /// new revision. A failed write is never retried.
    pub fn apply(
        &mut self,
        proposal_id: &str,
        project: &ProjectService,
        trust: WorkspaceTrust,
        now: SystemTime,
    ) -> Result<String, ProposalError> {
        let entry = self.live(proposal_id, AiDiffProposalStatus::Approved, now)?;
        if trust != WorkspaceTrust::Trusted {
            return Err(ProposalError::Untrusted);
        }
        let path = entry.review.proposal.target_path.clone();
        let base = entry.review.proposal.base_revision_token.clone();
        let after = entry.review.after.clone();
        // The path is checked again: it may have become a link since review.
        let outcome = read_target(project, &path).and_then(|bytes| {
            if revision_token_from_bytes(&bytes) != base {
                return Err(ProposalError::Conflict);
            }
            project
                .save_document(&path, after.as_bytes(), &base)
                .map_err(|_| ProposalError::WriteFailed)
        });
        self.set(
            proposal_id,
            if outcome.is_ok() {
                AiDiffProposalStatus::Applied
            } else {
                AiDiffProposalStatus::Conflict
            },
        );
        outcome
    }

    fn live(
        &mut self,
        proposal_id: &str,
        wanted: AiDiffProposalStatus,
        now: SystemTime,
    ) -> Result<&Entry, ProposalError> {
        let entry = self
            .entries
            .get(proposal_id)
            .ok_or(ProposalError::UnknownProposal)?;
        if entry.status != wanted {
            return Err(ProposalError::WrongState);
        }
        // A clock that moved backwards counts as expired.
        let fresh = now
            .duration_since(entry.created)
            .is_ok_and(|age| age < PROPOSAL_LIFETIME);
        if !fresh {
            self.set(proposal_id, AiDiffProposalStatus::Expired);
            return Err(ProposalError::Expired);
        }
        self.entries
            .get(proposal_id)
            .ok_or(ProposalError::UnknownProposal)
    }

    fn set(&mut self, proposal_id: &str, status: AiDiffProposalStatus) {
        if let Some(entry) = self.entries.get_mut(proposal_id) {
            entry.status = status;
            entry.review.proposal.status = wire(status);
            self.record(proposal_id, status);
        }
    }

    // Bounded by MAX_PROPOSALS entries with at most three changes each.
    fn record(&mut self, proposal_id: &str, status: AiDiffProposalStatus) {
        self.history.push((proposal_id.to_string(), status));
    }
}

fn wire(status: AiDiffProposalStatus) -> String {
    serde_json::to_value(status)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn patchable(path: &str) -> bool {
    !is_sensitive_path(path)
        && Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                PATCHABLE_EXTENSIONS
                    .iter()
                    .any(|allowed| extension.eq_ignore_ascii_case(allowed))
            })
}

fn read_target(project: &ProjectService, relative: &str) -> Result<Vec<u8>, ProposalError> {
    if !valid_relative(relative) {
        return Err(ProposalError::InvalidPath);
    }
    if !patchable(relative) {
        return Err(ProposalError::NotPatchable);
    }
    let real = contained_existing_path(project.workspace_root(), Path::new(relative))
        .map_err(|_| ProposalError::InvalidPath)?;
    // An 8.3 alias hides the real name.
    let name = real
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    if !patchable(name) {
        return Err(ProposalError::NotPatchable);
    }
    let size = std::fs::metadata(&real)
        .map_err(|_| ProposalError::InvalidPath)?
        .len();
    if size > MAX_PATCH_FILE_BYTES as u64 {
        return Err(ProposalError::NotPatchable);
    }
    project
        .read_document(&relative.to_string())
        .map(|(bytes, _)| bytes)
        .map_err(|_| ProposalError::InvalidPath)
}

/// Replaces 1-based line ranges, keeping the file's line ending and BOM.
/// Hunks must be in order and must not overlap; `lineCount` 0 inserts.
fn apply_hunks(before: &str, hunks: &[AiDiffHunk]) -> Result<String, ProposalError> {
    let body = before.strip_prefix(BOM).unwrap_or(before);
    let ending = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    if hunks.is_empty() {
        return Err(ProposalError::InvalidHunks);
    }
    let mut after = String::new();
    if body.len() != before.len() {
        after.push(BOM);
    }
    let mut next = 0;
    let mut last_start = None;
    for hunk in hunks {
        let start = (hunk.start_line as usize)
            .checked_sub(1)
            .ok_or(ProposalError::InvalidHunks)?;
        let end = start + hunk.line_count as usize;
        if start < next || end > lines.len() || last_start == Some(start) {
            return Err(ProposalError::InvalidHunks);
        }
        after.extend(lines[next..start].iter().copied());
        if !hunk.replacement.is_empty() {
            // Appending after an unterminated last line needs a break first.
            if start == lines.len() && !body.is_empty() && !body.ends_with('\n') {
                after.push_str(ending);
            }
            let text = hunk.replacement.replace("\r\n", "\n");
            after.push_str(&text.replace('\n', ending));
            // Terminate unless this replaces an unterminated end of file.
            let open_end = end == lines.len() && !body.ends_with('\n') && !body.is_empty();
            if !text.ends_with('\n') && !open_end {
                after.push_str(ending);
            }
        }
        next = end;
        last_start = Some(start);
    }
    after.extend(lines[next..].iter().copied());
    Ok(after)
}
