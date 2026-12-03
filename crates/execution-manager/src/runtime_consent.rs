//! Execution-specific, artifact-bound consent and immutable staging for
//! external runtime workers (`.NET` and `Node.js` synthetic qualification only).
//!
//! Python, `debugpy`, `netcoredbg`, Node `--inspect`, and arbitrary user-script
//! execution remain disabled.
//!
//! Security limitation: on Windows, a same-user process retains OS-level
//! privileges over the user account (e.g., process termination/debugging).
//! `StagedArtifact` prevents silent file/parent substitution and hard-link /
//! reparse-point aliasing between verification and spawn, not OS sandboxing.

use crate::external_worker::{
    EXPECTED_DOTNET_SHA256, EXPECTED_NODE_SHA256, sha256_hex_bytes, sha256_hex_file,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::Write;
#[cfg(windows)]
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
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
    UnsafeReparseOrHardLink,
}

/// Immutable, write-once staged artifact with open Windows handle locks held
/// for the entire worker lifetime:
/// - staged worker artifact (`FILE_SHARE_READ`)
/// - companion dependency files (e.g. `.runtimeconfig.json`, `.deps.json`) (`FILE_SHARE_READ`)
/// - staging directory (`FILE_SHARE_READ | FILE_SHARE_WRITE`, denying `FILE_SHARE_DELETE`)
/// - ancestor directories up to volume root (`FILE_SHARE_READ | FILE_SHARE_WRITE`, denying `FILE_SHARE_DELETE`)
/// - optional runtime executable (`dotnet.exe` / `node.exe`) (`FILE_SHARE_READ`)
pub struct StagedArtifact {
    pub staged_path: PathBuf,
    pub sha256: String,
    pub dependency_manifest_sha256: String,
    _read_lock: File,
    _dependency_locks: Vec<File>,
    _staging_dir_lock: File,
    _ancestor_locks: Vec<File>,
    _runtime_exe_lock: Option<File>,
}

impl StagedArtifact {
    pub fn stage_verified(
        source_path: &Path,
        staging_dir: &Path,
        consent_id: &str,
        expected_sha256: &str,
    ) -> Result<Self, ConsentError> {
        Self::stage_verified_with_runtime_and_dependencies(
            source_path,
            &[],
            None,
            staging_dir,
            consent_id,
            expected_sha256,
        )
    }

    pub fn stage_verified_with_dependencies(
        source_path: &Path,
        dependency_paths: &[&Path],
        staging_dir: &Path,
        consent_id: &str,
        expected_sha256: &str,
    ) -> Result<Self, ConsentError> {
        Self::stage_verified_with_runtime_and_dependencies(
            source_path,
            dependency_paths,
            None,
            staging_dir,
            consent_id,
            expected_sha256,
        )
    }

    pub fn stage_verified_with_runtime_and_dependencies(
        source_path: &Path,
        dependency_paths: &[&Path],
        runtime_exe_path: Option<&Path>,
        staging_dir: &Path,
        consent_id: &str,
        expected_sha256: &str,
    ) -> Result<Self, ConsentError> {
        if !source_path.is_absolute() || !staging_dir.is_absolute() {
            return Err(ConsentError::StagingFailed);
        }
        reject_reparse_ancestors(source_path)?;
        reject_hard_links(source_path)?;

        std::fs::create_dir_all(staging_dir).map_err(|_| ConsentError::StagingFailed)?;
        reject_reparse_ancestors(staging_dir)?;
        let canonical_staging =
            std::fs::canonicalize(staging_dir).map_err(|_| ConsentError::StagingFailed)?;

        let bytes = std::fs::read(source_path).map_err(|_| ConsentError::ArtifactReadFailed)?;
        let actual_sha = sha256_hex_bytes(&bytes);
        if !actual_sha.eq_ignore_ascii_case(expected_sha256) {
            return Err(ConsentError::ArtifactDigestChanged);
        }

        let ext = source_path
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or("bin");
        let staged_path = canonical_staging.join(format!("{consent_id}_{actual_sha}.{ext}"));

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

        reject_reparse_ancestors(&staged_path)?;
        reject_hard_links(&staged_path)?;

        let read_lock = open_share_read_lock(&staged_path)?;
        let staged_sha =
            sha256_hex_file(&staged_path).map_err(|_| ConsentError::ArtifactReadFailed)?;
        if !staged_sha.eq_ignore_ascii_case(expected_sha256) {
            return Err(ConsentError::ArtifactDigestChanged);
        }

        let mut dep_manifest_material = String::new();
        let mut dep_locks = Vec::with_capacity(dependency_paths.len());
        for dep in dependency_paths {
            reject_reparse_ancestors(dep)?;
            reject_hard_links(dep)?;
            let dep_lock = open_share_read_lock(dep)?;
            let dep_sha = sha256_hex_file(dep).map_err(|_| ConsentError::ArtifactReadFailed)?;
            if let Some(name) = dep.file_name().and_then(|n| n.to_str()) {
                dep_manifest_material.push_str(&format!("{name}={dep_sha}\n"));
            }
            dep_locks.push(dep_lock);
        }
        let dependency_manifest_sha256 = sha256_hex_bytes(dep_manifest_material.as_bytes());

        let staging_dir_lock = open_directory_no_delete_lock(&canonical_staging)?;
        let ancestor_locks = lock_ancestor_directories(&canonical_staging);
        let runtime_exe_lock = match runtime_exe_path {
            Some(exe) => {
                reject_reparse_ancestors(exe)?;
                reject_hard_links(exe)?;
                Some(open_share_read_lock(exe)?)
            }
            None => None,
        };

        Ok(Self {
            staged_path,
            sha256: staged_sha,
            dependency_manifest_sha256,
            _read_lock: read_lock,
            _dependency_locks: dep_locks,
            _staging_dir_lock: staging_dir_lock,
            _ancestor_locks: ancestor_locks,
            _runtime_exe_lock: runtime_exe_lock,
        })
    }
}

fn open_share_read_lock(path: &Path) -> Result<File, ConsentError> {
    let mut read_opts = OpenOptions::new();
    read_opts.read(true);
    #[cfg(windows)]
    {
        // FILE_SHARE_READ (1) only: denies FILE_SHARE_WRITE and FILE_SHARE_DELETE.
        read_opts.share_mode(1);
    }
    read_opts
        .open(path)
        .map_err(|_| ConsentError::StagingFailed)
}

fn open_directory_no_delete_lock(dir: &Path) -> Result<File, ConsentError> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        // FILE_SHARE_READ | FILE_SHARE_WRITE (3): allows sibling child file creation
        // while denying FILE_SHARE_DELETE (blocks renaming or deleting the directory).
        opts.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        opts.share_mode(1 | 2);
    }
    opts.open(dir).map_err(|_| ConsentError::StagingFailed)
}

fn lock_ancestor_directories(path: &Path) -> Vec<File> {
    let mut locks = Vec::new();
    let mut cur = path.parent();
    while let Some(dir) = cur {
        if dir.parent().is_none() {
            // Stop at filesystem/volume root (cannot be renamed).
            break;
        }
        if let Ok(lock) = open_directory_no_delete_lock(dir) {
            locks.push(lock);
        }
        cur = dir.parent();
    }
    locks
}

fn reject_reparse_ancestors(path: &Path) -> Result<(), ConsentError> {
    let mut cur = PathBuf::new();
    for comp in path.components() {
        cur.push(comp);
        if matches!(comp, std::path::Component::Prefix(_)) {
            continue;
        }
        if let Ok(meta) = std::fs::symlink_metadata(&cur) {
            if meta.file_type().is_symlink() {
                return Err(ConsentError::UnsafeReparseOrHardLink);
            }
            #[cfg(windows)]
            {
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
                if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                    return Err(ConsentError::UnsafeReparseOrHardLink);
                }
            }
        }
    }
    Ok(())
}

fn reject_hard_links(path: &Path) -> Result<(), ConsentError> {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct ByHandleFileInformation {
            file_attributes: u32,
            creation_time: [u32; 2],
            last_access_time: [u32; 2],
            last_write_time: [u32; 2],
            volume_serial_number: u32,
            file_size_high: u32,
            file_size_low: u32,
            number_of_links: u32,
            file_index_high: u32,
            file_index_low: u32,
        }
        unsafe extern "system" {
            fn GetFileInformationByHandle(
                hFile: *mut std::ffi::c_void,
                lpFileInformation: *mut ByHandleFileInformation,
            ) -> i32;
        }
        let file = File::open(path).map_err(|_| ConsentError::ArtifactReadFailed)?;
        let mut info = ByHandleFileInformation::default();
        let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
        if ok != 0 && info.number_of_links > 1 {
            return Err(ConsentError::UnsafeReparseOrHardLink);
        }
    }
    #[cfg(not(windows))]
    let _ = path;
    Ok(())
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
