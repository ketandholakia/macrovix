//! Execution-specific, artifact-bound consent and immutable staging for
//! external runtime workers (`.NET` and `Node.js` synthetic qualification only).
//!
//! Python, `debugpy`, `netcoredbg`, Node `--inspect`, and arbitrary user-script
//! execution remain disabled.

use crate::external_worker::{EXPECTED_DOTNET_SHA256, EXPECTED_NODE_SHA256, sha256_hex_file};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::Write;
#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExternalRuntimeKind {
    DotNet,
    NodeJs,
}

impl ExternalRuntimeKind {
    pub fn expected_executable_sha256(self) -> &'static str {
        match self {
            Self::DotNet => EXPECTED_DOTNET_SHA256,
            Self::NodeJs => EXPECTED_NODE_SHA256,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactBoundConsent {
    pub consent_id: String,
    pub actor: String,
    pub workspace_id: String,
    pub project_id: String,
    pub runtime: ExternalRuntimeKind,
    pub executable_sha256: String,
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
    pub project_id: String,
    pub runtime: ExternalRuntimeKind,
    pub executable_sha256: String,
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
    ProjectMismatch,
    RuntimeMismatch,
    ExecutableDigestMismatch,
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
    StagingFailed,
}

/// Immutable, read-only staged artifact with an open share-read lock handle
/// so external writers cannot substitute bytes between verification and spawn.
pub struct StagedArtifact {
    pub staged_path: PathBuf,
    pub sha256: String,
    _read_lock: File,
}

impl StagedArtifact {
    pub fn stage_verified(
        source_path: &Path,
        staging_dir: &Path,
        consent_id: &str,
        expected_sha256: &str,
    ) -> Result<Self, ConsentError> {
        let bytes = std::fs::read(source_path).map_err(|_| ConsentError::ArtifactReadFailed)?;
        let actual_sha = crate::external_worker::sha256_hex_bytes(&bytes);
        if !actual_sha.eq_ignore_ascii_case(expected_sha256) {
            return Err(ConsentError::ArtifactDigestChanged);
        }

        std::fs::create_dir_all(staging_dir).map_err(|_| ConsentError::StagingFailed)?;
        let ext = source_path
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or("bin");
        let staged_path = staging_dir.join(format!("{consent_id}_{actual_sha}.{ext}"));

        if !staged_path.exists() {
            {
                let mut out = OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&staged_path)
                    .map_err(|_| ConsentError::StagingFailed)?;
                out.write_all(&bytes)
                    .map_err(|_| ConsentError::StagingFailed)?;
                out.sync_all().map_err(|_| ConsentError::StagingFailed)?;
            }

            let mut perms = std::fs::metadata(&staged_path)
                .map_err(|_| ConsentError::StagingFailed)?
                .permissions();
            perms.set_readonly(true);
            std::fs::set_permissions(&staged_path, perms)
                .map_err(|_| ConsentError::StagingFailed)?;
        }

        let mut read_opts = OpenOptions::new();
        read_opts.read(true);
        #[cfg(windows)]
        {
            // FILE_SHARE_READ (1) only: blocks concurrent FILE_SHARE_WRITE / substitution.
            read_opts.share_mode(1);
        }
        let read_lock = read_opts
            .open(&staged_path)
            .map_err(|_| ConsentError::StagingFailed)?;

        let staged_sha =
            sha256_hex_file(&staged_path).map_err(|_| ConsentError::ArtifactReadFailed)?;
        if !staged_sha.eq_ignore_ascii_case(expected_sha256) {
            return Err(ConsentError::ArtifactDigestChanged);
        }

        Ok(Self {
            staged_path,
            sha256: staged_sha,
            _read_lock: read_lock,
        })
    }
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
            || consent.project_id.trim().is_empty()
            || consent.context_id.trim().is_empty()
            || consent.approved_artifact_sha256.len() != 64
            || !consent
                .approved_artifact_sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit())
            || !consent
                .executable_sha256
                .eq_ignore_ascii_case(consent.runtime.expected_executable_sha256())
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

    /// Authorize, atomically consume, and immutably stage the verified artifact.
    pub fn authorize_consume_and_stage(
        &mut self,
        req: &ConsentDispatchRequest,
        staging_dir: &Path,
    ) -> Result<StagedArtifact, ConsentError> {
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
        if consent.project_id != req.project_id {
            return Err(ConsentError::ProjectMismatch);
        }
        if consent.runtime != req.runtime {
            return Err(ConsentError::RuntimeMismatch);
        }
        if !consent
            .executable_sha256
            .eq_ignore_ascii_case(&req.executable_sha256)
            || !req
                .executable_sha256
                .eq_ignore_ascii_case(req.runtime.expected_executable_sha256())
        {
            return Err(ConsentError::ExecutableDigestMismatch);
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

        let staged = StagedArtifact::stage_verified(
            &req.artifact_path,
            staging_dir,
            &consent.consent_id,
            &consent.approved_artifact_sha256,
        )?;

        consent.consumed = true;
        self.seen_execution_ids.insert(req.execution_id.clone());
        Ok(staged)
    }
}

fn paths_match(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .replace('\\', "/")
        .eq_ignore_ascii_case(&b.to_string_lossy().replace('\\', "/"))
}
