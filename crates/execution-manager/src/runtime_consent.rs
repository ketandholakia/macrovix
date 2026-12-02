//! Execution-specific, artifact-bound consent for external runtime workers
//! (`.NET` and `Node.js` synthetic worker qualification only; offline/gated).
//!
//! Python, `debugpy`, `netcoredbg`, Node `--inspect`, and arbitrary user-script
//! execution remain disabled.

use crate::external_worker::sha256_hex_file;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExternalRuntimeKind {
    DotNet,
    NodeJs,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactBoundConsent {
    pub consent_id: String,
    pub actor: String,
    pub workspace_id: String,
    pub runtime: ExternalRuntimeKind,
    pub artifact_path: PathBuf,
    pub approved_artifact_sha256: String,
    pub arguments_summary: String,
    pub context_id: String,
    pub issued_at_epoch_ms: u64,
    pub expires_at_epoch_ms: u64,
    pub revoked: bool,
    pub consumed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsentDispatchRequest {
    pub execution_id: String,
    pub consent_id: String,
    pub actor: String,
    pub workspace_id: String,
    pub runtime: ExternalRuntimeKind,
    pub artifact_path: PathBuf,
    pub arguments_summary: String,
    pub context_id: String,
    pub now_epoch_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConsentError {
    ConsentNotFound,
    ActorMismatch,
    WorkspaceMismatch,
    RuntimeMismatch,
    ArtifactPathMismatch,
    ArtifactDigestChanged,
    ArgumentsMismatch,
    ContextMismatch,
    ConsentExpired,
    ConsentRevoked,
    ConsentAlreadyConsumed,
    DuplicateExecutionId,
    RecoveryBlocked,
    ArtifactReadFailed,
}

#[derive(Debug, Default)]
pub struct ArtifactConsentRegistry {
    consents: BTreeMap<String, ArtifactBoundConsent>,
    seen_execution_ids: BTreeSet<String>,
    recovery_blocked: bool,
}

impl ArtifactConsentRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_recovery_blocked(&self) -> bool {
        self.recovery_blocked
    }

    pub fn set_recovery_blocked(&mut self, blocked: bool) {
        self.recovery_blocked = blocked;
    }

    pub fn register(&mut self, mut consent: ArtifactBoundConsent) -> Result<(), &'static str> {
        if consent.consent_id.trim().is_empty()
            || consent.actor.trim().is_empty()
            || consent.workspace_id.trim().is_empty()
            || consent.context_id.trim().is_empty()
            || consent.approved_artifact_sha256.len() != 64
            || !consent
                .approved_artifact_sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit())
        {
            return Err("Invalid artifact-bound consent fields.");
        }
        consent.consumed = false;
        self.consents.insert(consent.consent_id.clone(), consent);
        Ok(())
    }

    pub fn revoke(&mut self, consent_id: &str) -> bool {
        if let Some(c) = self.consents.get_mut(consent_id) {
            c.revoked = true;
            return true;
        }
        false
    }

    /// Authorize and atomically consume a single execution-specific consent
    /// after re-computing the artifact SHA-256 on disk.
    pub fn authorize_and_consume(
        &mut self,
        req: &ConsentDispatchRequest,
    ) -> Result<String, ConsentError> {
        if self.recovery_blocked {
            return Err(ConsentError::RecoveryBlocked);
        }
        if self.seen_execution_ids.contains(&req.execution_id) {
            return Err(ConsentError::DuplicateExecutionId);
        }
        let consent = self
            .consents
            .get_mut(&req.consent_id)
            .ok_or(ConsentError::ConsentNotFound)?;

        if consent.revoked {
            return Err(ConsentError::ConsentRevoked);
        }
        if consent.consumed {
            return Err(ConsentError::ConsentAlreadyConsumed);
        }
        if req.now_epoch_ms >= consent.expires_at_epoch_ms {
            return Err(ConsentError::ConsentExpired);
        }
        if consent.actor != req.actor {
            return Err(ConsentError::ActorMismatch);
        }
        if consent.workspace_id != req.workspace_id {
            return Err(ConsentError::WorkspaceMismatch);
        }
        if consent.runtime != req.runtime {
            return Err(ConsentError::RuntimeMismatch);
        }
        if consent.arguments_summary != req.arguments_summary {
            return Err(ConsentError::ArgumentsMismatch);
        }
        if consent.context_id != req.context_id {
            return Err(ConsentError::ContextMismatch);
        }
        if !paths_match(&consent.artifact_path, &req.artifact_path) {
            return Err(ConsentError::ArtifactPathMismatch);
        }

        let live_sha =
            sha256_hex_file(&req.artifact_path).map_err(|_| ConsentError::ArtifactReadFailed)?;
        if !live_sha.eq_ignore_ascii_case(&consent.approved_artifact_sha256) {
            return Err(ConsentError::ArtifactDigestChanged);
        }

        consent.consumed = true;
        self.seen_execution_ids.insert(req.execution_id.clone());
        Ok(live_sha)
    }
}

fn paths_match(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .replace('\\', "/")
        .eq_ignore_ascii_case(&b.to_string_lossy().replace('\\', "/"))
}
