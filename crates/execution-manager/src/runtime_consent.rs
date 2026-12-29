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

pub fn open_share_read_lock(path: &Path) -> Result<File, ConsentError> {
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

pub(crate) fn open_directory_no_delete_lock(dir: &Path) -> Result<File, ConsentError> {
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

pub(crate) fn lock_ancestor_directories(path: &Path) -> Vec<File> {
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

pub fn reject_reparse_ancestors(path: &Path) -> Result<(), ConsentError> {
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

pub fn reject_hard_links(path: &Path) -> Result<(), ConsentError> {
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

const MAX_WORKSPACE_MJS_MODULES: usize = 32;
const MAX_WORKSPACE_MJS_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceMjsModule {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub sha256: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MjsDependencyClosure {
    pub entry_rel_path: String,
    pub entry_abs_path: PathBuf,
    pub entry_sha256: String,
    pub dependency_manifest_sha256: String,
    pub source_revision: String,
    pub dependency_rel_paths: Vec<String>,
    pub modules: Vec<WorkspaceMjsModule>,
}

pub fn analyze_mjs_dependency_closure(
    project_root: &Path,
    entry_rel: &str,
) -> Result<MjsDependencyClosure, &'static str> {
    if !project_root.is_absolute() {
        return Err("Project root must be an absolute path.");
    }
    reject_reparse_ancestors(project_root).map_err(|_| "Unsafe reparse point in project root.")?;
    let canonical_root =
        std::fs::canonicalize(project_root).map_err(|_| "Project root does not exist.")?;

    let normalized_entry = normalize_workspace_rel_mjs(entry_rel)?;
    let mut visited: BTreeMap<String, WorkspaceMjsModule> = BTreeMap::new();
    let mut queue = vec![normalized_entry.clone()];
    let mut total_bytes = 0usize;

    while let Some(rel) = queue.pop() {
        if visited.contains_key(&rel) {
            continue;
        }
        if visited.len() >= MAX_WORKSPACE_MJS_MODULES {
            return Err("Workspace script exceeds maximum supported local module count (32).");
        }
        let abs = canonical_root.join(rel.replace('/', "\\"));
        reject_reparse_ancestors(&abs)
            .map_err(|_| "Unsafe reparse point in workspace script path.")?;
        let canonical_file =
            std::fs::canonicalize(&abs).map_err(|_| "Workspace script or dependency missing.")?;
        if !canonical_file.starts_with(&canonical_root) {
            return Err("Workspace script dependency escapes project root.");
        }
        reject_hard_links(&canonical_file)
            .map_err(|_| "Hard-linked workspace script files are not permitted.")?;
        let meta = std::fs::metadata(&canonical_file)
            .map_err(|_| "Workspace script metadata unavailable.")?;
        if !meta.is_file() {
            return Err("Workspace script target is not a regular file.");
        }
        let bytes =
            std::fs::read(&canonical_file).map_err(|_| "Could not read workspace script.")?;
        total_bytes = total_bytes.saturating_add(bytes.len());
        if total_bytes > MAX_WORKSPACE_MJS_BYTES {
            return Err("Workspace script closure exceeds maximum total size (2 MiB).");
        }
        let text =
            std::str::from_utf8(&bytes).map_err(|_| "Workspace script must be valid UTF-8.")?;
        let specifiers = extract_supported_mjs_specifiers(text)?;
        for spec in specifiers {
            if spec.starts_with("node:") {
                continue;
            }
            let dep_rel = resolve_relative_mjs_specifier(&rel, &spec)?;
            if !visited.contains_key(&dep_rel) {
                queue.push(dep_rel);
            }
        }
        let sha256 = sha256_hex_bytes(&bytes);
        visited.insert(
            rel.clone(),
            WorkspaceMjsModule {
                rel_path: rel,
                abs_path: canonical_file,
                sha256,
                bytes,
            },
        );
    }

    let entry = visited
        .get(&normalized_entry)
        .ok_or("Entry module missing from closure.")?;
    let entry_sha256 = entry.sha256.clone();
    let entry_abs_path = entry.abs_path.clone();

    let mut dep_rel_paths = Vec::new();
    let mut manifest_material = String::new();
    for (rel, module) in &visited {
        if rel != &normalized_entry {
            dep_rel_paths.push(rel.clone());
        }
        manifest_material.push_str(&format!("{rel}={}\n", module.sha256));
    }
    let dependency_manifest_sha256 = sha256_hex_bytes(manifest_material.as_bytes());
    let source_revision = sha256_hex_bytes(
        format!("entry={entry_sha256}\nmanifest={dependency_manifest_sha256}\n").as_bytes(),
    );
    let modules: Vec<WorkspaceMjsModule> = visited.into_values().collect();

    Ok(MjsDependencyClosure {
        entry_rel_path: normalized_entry,
        entry_abs_path,
        entry_sha256,
        dependency_manifest_sha256,
        source_revision,
        dependency_rel_paths: dep_rel_paths,
        modules,
    })
}

fn normalize_workspace_rel_mjs(rel: &str) -> Result<String, &'static str> {
    let trimmed = rel.trim().replace('\\', "/");
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.contains(':')
        || trimmed.contains('\0')
    {
        return Err("Entry path must be a workspace-relative .mjs path.");
    }
    let mut parts = Vec::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.eq_ignore_ascii_case("node_modules") {
            return Err("Unsafe or unsupported path segment in workspace .mjs path.");
        }
        parts.push(seg);
    }
    let normalized = parts.join("/");
    if !normalized.to_ascii_lowercase().ends_with(".mjs") {
        return Err("Only explicit .mjs entry files are supported.");
    }
    Ok(normalized)
}

fn resolve_relative_mjs_specifier(from_rel: &str, spec: &str) -> Result<String, &'static str> {
    if !spec.starts_with("./") && !spec.starts_with("../") {
        return Err("Only relative .mjs imports or node:* built-ins are supported.");
    }
    if spec.contains('\\') || spec.contains('?') || spec.contains('#') || spec.contains('\0') {
        return Err("Unsupported import specifier syntax.");
    }
    let mut stack: Vec<&str> = from_rel.split('/').collect();
    stack.pop(); // drop current filename
    for seg in spec.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            if stack.pop().is_none() {
                return Err("Relative import escapes project root.");
            }
            continue;
        }
        if seg.eq_ignore_ascii_case("node_modules") {
            return Err("Imports from node_modules are not supported.");
        }
        stack.push(seg);
    }
    if stack.is_empty() {
        return Err("Invalid empty import target.");
    }
    let joined = stack.join("/");
    if !joined.to_ascii_lowercase().ends_with(".mjs") {
        return Err("Only local .mjs ES module dependencies are supported.");
    }
    Ok(joined)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum JsTok {
    Ident(String),
    Str { value: String, has_escape: bool },
    Punct(char),
}

fn tokenize_js_for_esm(src: &str) -> Vec<JsTok> {
    let bytes = src.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Line comment
        if i + 1 < bytes.len() && b == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comment
        if i + 1 < bytes.len() && b == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        // Single or double quoted string
        if b == b'"' || b == b'\'' {
            let quote = b;
            i += 1;
            let mut val = String::new();
            let mut has_escape = false;
            while i < bytes.len() {
                let c = bytes[i];
                if c == b'\\' {
                    has_escape = true;
                    val.push('\\');
                    i += 1;
                    if i < bytes.len() {
                        let ch = src[i..].chars().next().unwrap();
                        val.push(ch);
                        i += ch.len_utf8();
                    }
                    continue;
                }
                if c == quote {
                    i += 1;
                    break;
                }
                let ch = src[i..].chars().next().unwrap();
                val.push(ch);
                i += ch.len_utf8();
            }
            tokens.push(JsTok::Str {
                value: val,
                has_escape,
            });
            continue;
        }
        // Template literal: skip literal text, but continue tokenizing inside `${...}`
        if b == b'`' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'`' {
                    i += 1;
                    break;
                }
                if i + 1 < bytes.len() && bytes[i] == b'$' && bytes[i + 1] == b'{' {
                    i += 2;
                    let mut depth = 1usize;
                    let start = i;
                    while i < bytes.len() && depth > 0 {
                        if bytes[i] == b'{' {
                            depth += 1;
                        } else if bytes[i] == b'}' {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        i += 1;
                    }
                    tokens.extend(tokenize_js_for_esm(&src[start..i]));
                    if i < bytes.len() && bytes[i] == b'}' {
                        i += 1;
                    }
                    continue;
                }
                i += 1;
            }
            continue;
        }
        // Identifier
        let ch = src[i..].chars().next().unwrap();
        if ch.is_ascii_alphabetic() || ch == '_' || ch == '$' {
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let c = src[i..].chars().next().unwrap();
                if c.is_ascii_alphanumeric() || c == '_' || c == '$' {
                    i += c.len_utf8();
                } else {
                    break;
                }
            }
            tokens.push(JsTok::Ident(src[start..i].to_string()));
            continue;
        }
        tokens.push(JsTok::Punct(ch));
        i += ch.len_utf8();
    }
    tokens
}

pub fn extract_supported_mjs_specifiers(src: &str) -> Result<Vec<String>, &'static str> {
    let tokens = tokenize_js_for_esm(src);
    if tokens
        .iter()
        .any(|t| matches!(t, JsTok::Ident(id) if id == "createRequire"))
    {
        return Err("createRequire is not supported in Stage C workspace scripts.");
    }
    let mut specifiers = Vec::new();
    let mut i = 0;

    while i < tokens.len() {
        match &tokens[i] {
            JsTok::Ident(id) if id == "require" => {
                if matches!(tokens.get(i + 1), Some(JsTok::Punct('('))) {
                    return Err(
                        "CommonJS require() is not supported; use static ES module imports.",
                    );
                }
            }
            JsTok::Ident(id) if id == "createRequire" => {
                return Err("createRequire is not supported in Stage C workspace scripts.");
            }
            JsTok::Ident(id) if id == "import" => {
                // Dynamic import(...) or import.meta
                if matches!(tokens.get(i + 1), Some(JsTok::Punct('('))) {
                    return Err("Dynamic import() is not supported in Stage C workspace scripts.");
                }
                // Side-effect import: import "..."
                if let Some(JsTok::Str { value, has_escape }) = tokens.get(i + 1) {
                    if *has_escape {
                        return Err("Escaped module specifiers are not supported.");
                    }
                    if matches!(tokens.get(i + 2), Some(JsTok::Ident(kw)) if kw == "with" || kw == "assert")
                    {
                        return Err("Import attributes are not supported.");
                    }
                    specifiers.push(value.clone());
                    i += 2;
                    continue;
                }
                // Multiline / static import ... from "..."
                let mut j = i + 1;
                while j < tokens.len() {
                    if matches!(tokens[j], JsTok::Punct(';')) {
                        break;
                    }
                    if matches!(&tokens[j], JsTok::Ident(kw) if kw == "from") {
                        if let Some(JsTok::Str { value, has_escape }) = tokens.get(j + 1) {
                            if *has_escape {
                                return Err("Escaped module specifiers are not supported.");
                            }
                            if matches!(tokens.get(j + 2), Some(JsTok::Ident(kw)) if kw == "with" || kw == "assert")
                            {
                                return Err("Import attributes are not supported.");
                            }
                            specifiers.push(value.clone());
                            j += 2;
                        }
                        break;
                    }
                    j += 1;
                }
                i = j;
                continue;
            }
            JsTok::Ident(id) if id == "export" => {
                // Only capture `export ... from "..."` (supporting multiline braces)
                let mut j = i + 1;
                let mut brace_depth = 0usize;
                while j < tokens.len() {
                    match &tokens[j] {
                        JsTok::Punct('{') => brace_depth += 1,
                        JsTok::Punct('}') => brace_depth = brace_depth.saturating_sub(1),
                        JsTok::Punct(';') if brace_depth == 0 => break,
                        JsTok::Ident(kw) if kw == "from" && brace_depth == 0 => {
                            if let Some(JsTok::Str { value, has_escape }) = tokens.get(j + 1) {
                                if *has_escape {
                                    return Err("Escaped module specifiers are not supported.");
                                }
                                if matches!(tokens.get(j + 2), Some(JsTok::Ident(akw)) if akw == "with" || akw == "assert")
                                {
                                    return Err("Import attributes are not supported.");
                                }
                                specifiers.push(value.clone());
                                j += 2;
                            }
                            break;
                        }
                        JsTok::Ident(kw)
                            if brace_depth == 0
                                && matches!(
                                    kw.as_str(),
                                    "function"
                                        | "async"
                                        | "const"
                                        | "let"
                                        | "var"
                                        | "class"
                                        | "default"
                                ) =>
                        {
                            break;
                        }
                        _ => {}
                    }
                    j += 1;
                }
                i = j;
                continue;
            }
            _ => {}
        }
        i += 1;
    }

    for spec in &specifiers {
        if spec.starts_with("file:")
            || spec.starts_with("http:")
            || spec.starts_with("https:")
            || spec.starts_with("data:")
        {
            return Err("URL module specifiers (file:, http:, https:, data:) are not supported.");
        }
    }
    Ok(specifiers)
}

pub struct StagedWorkspaceScript {
    pub staged_root: PathBuf,
    pub staged_entry_path: PathBuf,
    pub entry_sha256: String,
    pub dependency_manifest_sha256: String,
    pub source_revision: String,
    _file_locks: Vec<File>,
    _dir_locks: Vec<File>,
    _runtime_exe_lock: Option<File>,
}

impl StagedWorkspaceScript {
    pub fn stage_verified(
        closure: &MjsDependencyClosure,
        runtime_exe_path: Option<&Path>,
        staging_root: &Path,
    ) -> Result<Self, ConsentError> {
        if !staging_root.is_absolute() {
            return Err(ConsentError::StagingFailed);
        }
        reject_reparse_ancestors(staging_root)?;
        std::fs::create_dir_all(staging_root).map_err(|_| ConsentError::StagingFailed)?;
        reject_reparse_ancestors(staging_root)?;
        let canonical_root =
            std::fs::canonicalize(staging_root).map_err(|_| ConsentError::StagingFailed)?;

        let mut file_locks = Vec::with_capacity(closure.modules.len());
        let mut dir_set: BTreeSet<PathBuf> = BTreeSet::new();
        dir_set.insert(canonical_root.clone());

        for module in &closure.modules {
            let live_sha =
                sha256_hex_file(&module.abs_path).map_err(|_| ConsentError::ArtifactReadFailed)?;
            if !live_sha.eq_ignore_ascii_case(&module.sha256) {
                return Err(ConsentError::ArtifactDigestChanged);
            }
            reject_reparse_ancestors(&module.abs_path)?;
            reject_hard_links(&module.abs_path)?;

            let target = canonical_root.join(module.rel_path.replace('/', "\\"));
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|_| ConsentError::StagingFailed)?;
                reject_reparse_ancestors(parent)?;
                dir_set.insert(parent.to_path_buf());
            }

            {
                let mut out = OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&target)
                    .map_err(|_| ConsentError::StagingFailed)?;
                out.write_all(&module.bytes)
                    .map_err(|_| ConsentError::StagingFailed)?;
                out.sync_all().map_err(|_| ConsentError::StagingFailed)?;
            }
            let mut perms = std::fs::metadata(&target)
                .map_err(|_| ConsentError::StagingFailed)?
                .permissions();
            perms.set_readonly(true);
            std::fs::set_permissions(&target, perms).map_err(|_| ConsentError::StagingFailed)?;

            reject_reparse_ancestors(&target)?;
            reject_hard_links(&target)?;
            let lock = open_share_read_lock(&target)?;
            let staged_sha =
                sha256_hex_file(&target).map_err(|_| ConsentError::ArtifactReadFailed)?;
            if !staged_sha.eq_ignore_ascii_case(&module.sha256) {
                return Err(ConsentError::ArtifactDigestChanged);
            }
            file_locks.push(lock);
        }

        let mut dir_locks = Vec::new();
        for d in dir_set {
            dir_locks.push(open_directory_no_delete_lock(&d)?);
        }
        dir_locks.extend(lock_ancestor_directories(&canonical_root));

        let runtime_exe_lock = match runtime_exe_path {
            Some(exe) => {
                reject_reparse_ancestors(exe)?;
                reject_hard_links(exe)?;
                Some(open_share_read_lock(exe)?)
            }
            None => None,
        };

        let staged_entry_path = canonical_root.join(closure.entry_rel_path.replace('/', "\\"));
        Ok(Self {
            staged_root: canonical_root,
            staged_entry_path,
            entry_sha256: closure.entry_sha256.clone(),
            dependency_manifest_sha256: closure.dependency_manifest_sha256.clone(),
            source_revision: closure.source_revision.clone(),
            _file_locks: file_locks,
            _dir_locks: dir_locks,
            _runtime_exe_lock: runtime_exe_lock,
        })
    }

    pub fn cleanup_staged_root(staged_root: &Path) {
        if let Ok(entries) = std::fs::read_dir(staged_root) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    Self::cleanup_staged_root(&p);
                } else if let Ok(meta) = std::fs::metadata(&p) {
                    #[allow(clippy::permissions_set_readonly_false)]
                    {
                        let mut perms = meta.permissions();
                        perms.set_readonly(false);
                        let _ = std::fs::set_permissions(&p, perms);
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(staged_root);
    }
}

const MAX_DOTNET_CLOSURE_FILES: usize = 64;
const MAX_DOTNET_CLOSURE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DotnetClosureFile {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub sha256: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DotnetPrebuiltClosure {
    pub entry_rel_path: String,
    pub entry_stage_rel_path: String,
    pub runtimeconfig_stage_rel_path: String,
    pub deps_stage_rel_path: String,
    pub entry_sha256: String,
    pub dependency_manifest_sha256: String,
    pub source_revision: String,
    pub runtime_target: String,
    pub dependency_rel_paths: Vec<String>,
    pub files: Vec<DotnetClosureFile>,
}

pub fn normalize_workspace_rel_dll(rel: &str) -> Result<String, &'static str> {
    let trimmed = rel.trim().replace('\\', "/");
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.contains(':')
        || trimmed.contains('\0')
    {
        return Err("Entry path must be a workspace-relative .dll path.");
    }
    let mut parts = Vec::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err("Unsafe or unsupported path segment in workspace .dll path.");
        }
        parts.push(seg);
    }
    let normalized = parts.join("/");
    if !normalized.to_ascii_lowercase().ends_with(".dll") {
        return Err("Only explicit prebuilt .dll entry assemblies are supported.");
    }
    Ok(normalized)
}

pub fn verify_workspace_regular_file(
    canonical_root: &Path,
    abs: &Path,
    max_bytes: usize,
) -> Result<(PathBuf, Vec<u8>, String), &'static str> {
    reject_reparse_ancestors(abs)
        .map_err(|_| "Unsafe reparse point in workspace artifact path.")?;
    let canonical_file = std::fs::canonicalize(abs)
        .map_err(|_| "Required workspace artifact or dependency is missing.")?;
    if !canonical_file.starts_with(canonical_root) {
        return Err("Workspace artifact or dependency escapes project root.");
    }
    reject_hard_links(&canonical_file)
        .map_err(|_| "Hard-linked workspace artifact files are not permitted.")?;
    let meta = std::fs::metadata(&canonical_file)
        .map_err(|_| "Workspace artifact metadata unavailable.")?;
    if !meta.is_file() {
        return Err("Workspace artifact target is not a regular file.");
    }
    let bytes = std::fs::read(&canonical_file).map_err(|_| "Could not read workspace artifact.")?;
    if bytes.len() > max_bytes {
        return Err("Workspace artifact exceeds maximum allowed size.");
    }
    let sha = sha256_hex_bytes(&bytes);
    Ok((canonical_file, bytes, sha))
}

pub(crate) fn read_verified_regular_file(
    canonical_root: &Path,
    abs: &Path,
    total_bytes: &mut usize,
) -> Result<(PathBuf, Vec<u8>, String), &'static str> {
    let remaining = MAX_DOTNET_CLOSURE_BYTES.saturating_sub(*total_bytes);
    let (canonical_file, bytes, sha) =
        verify_workspace_regular_file(canonical_root, abs, remaining)?;
    *total_bytes = total_bytes.saturating_add(bytes.len());
    if *total_bytes > MAX_DOTNET_CLOSURE_BYTES {
        return Err("Prebuilt .NET closure exceeds maximum total size (64 MiB).");
    }
    Ok((canonical_file, bytes, sha))
}

pub fn analyze_prebuilt_dotnet_closure(
    project_root: &Path,
    entry_rel: &str,
) -> Result<DotnetPrebuiltClosure, &'static str> {
    if !project_root.is_absolute() {
        return Err("Project root must be an absolute path.");
    }
    reject_reparse_ancestors(project_root).map_err(|_| "Unsafe reparse point in project root.")?;
    let canonical_root =
        std::fs::canonicalize(project_root).map_err(|_| "Project root does not exist.")?;

    let normalized_entry = normalize_workspace_rel_dll(entry_rel)?;
    let entry_abs = canonical_root.join(normalized_entry.replace('/', "\\"));
    let mut total_bytes = 0usize;
    let (canonical_entry, entry_bytes, entry_sha256) =
        read_verified_regular_file(&canonical_root, &entry_abs, &mut total_bytes)?;

    let entry_dir = canonical_entry
        .parent()
        .ok_or("Invalid entry assembly directory.")?
        .to_path_buf();
    let stem = canonical_entry
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("Invalid entry assembly file name.")?;
    let entry_file_name = canonical_entry
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("Invalid entry assembly file name.")?
        .to_string();

    let rc_name = format!("{stem}.runtimeconfig.json");
    let deps_name = format!("{stem}.deps.json");
    let (rc_abs, rc_bytes, rc_sha) =
        read_verified_regular_file(&canonical_root, &entry_dir.join(&rc_name), &mut total_bytes)?;
    let (deps_abs, deps_bytes, deps_sha) = read_verified_regular_file(
        &canonical_root,
        &entry_dir.join(&deps_name),
        &mut total_bytes,
    )?;

    validate_runtimeconfig_json(&rc_bytes)?;
    let (runtime_target, extra_assets) = validate_deps_json(&deps_bytes)?;

    let mut files_map: BTreeMap<String, DotnetClosureFile> = BTreeMap::new();
    files_map.insert(
        entry_file_name.clone(),
        DotnetClosureFile {
            rel_path: entry_file_name.clone(),
            abs_path: canonical_entry,
            sha256: entry_sha256.clone(),
            bytes: entry_bytes,
        },
    );
    files_map.insert(
        rc_name.clone(),
        DotnetClosureFile {
            rel_path: rc_name.clone(),
            abs_path: rc_abs,
            sha256: rc_sha,
            bytes: rc_bytes,
        },
    );
    files_map.insert(
        deps_name.clone(),
        DotnetClosureFile {
            rel_path: deps_name.clone(),
            abs_path: deps_abs,
            sha256: deps_sha,
            bytes: deps_bytes,
        },
    );

    for asset_rel in extra_assets {
        let clean_rel = asset_rel.replace('\\', "/");
        if clean_rel.starts_with('/') || clean_rel.contains("..") || clean_rel.contains(':') {
            return Err("Unsafe relative asset path in .deps.json.");
        }
        // `dotnet build` outputs dependencies either at `entry_dir/<asset_rel>` or flat in `entry_dir/<filename>`.
        let candidate_nested = entry_dir.join(clean_rel.replace('/', "\\"));
        let candidate = if candidate_nested.exists() {
            (clean_rel.clone(), candidate_nested)
        } else if let Some(fname) = Path::new(&clean_rel).file_name().and_then(|n| n.to_str()) {
            (fname.to_string(), entry_dir.join(fname))
        } else {
            return Err("Unsupported asset path in .deps.json.");
        };

        if files_map.contains_key(&candidate.0) {
            continue;
        }
        if files_map.len() >= MAX_DOTNET_CLOSURE_FILES {
            return Err("Prebuilt .NET closure exceeds maximum file count (64).");
        }
        let (abs, bytes, sha) =
            read_verified_regular_file(&canonical_root, &candidate.1, &mut total_bytes)?;
        files_map.insert(
            candidate.0.clone(),
            DotnetClosureFile {
                rel_path: candidate.0,
                abs_path: abs,
                sha256: sha,
                bytes,
            },
        );
    }

    let mut dep_rel_paths = Vec::new();
    let mut manifest_material = String::new();
    for (rel, f) in &files_map {
        if rel != &entry_file_name {
            dep_rel_paths.push(rel.clone());
        }
        manifest_material.push_str(&format!("{rel}={}\n", f.sha256));
    }
    let dependency_manifest_sha256 = sha256_hex_bytes(manifest_material.as_bytes());
    let source_revision = sha256_hex_bytes(
        format!("entry={entry_sha256}\nmanifest={dependency_manifest_sha256}\n").as_bytes(),
    );

    Ok(DotnetPrebuiltClosure {
        entry_rel_path: normalized_entry,
        entry_stage_rel_path: entry_file_name,
        runtimeconfig_stage_rel_path: rc_name,
        deps_stage_rel_path: deps_name,
        entry_sha256,
        dependency_manifest_sha256,
        source_revision,
        runtime_target,
        dependency_rel_paths: dep_rel_paths,
        files: files_map.into_values().collect(),
    })
}

fn validate_runtimeconfig_json(bytes: &[u8]) -> Result<(), &'static str> {
    let val: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| "Invalid .runtimeconfig.json.")?;
    let opts = val
        .get("runtimeOptions")
        .and_then(|v| v.as_object())
        .ok_or("Missing runtimeOptions in .runtimeconfig.json.")?;

    if let Some(tfm) = opts.get("tfm").and_then(|v| v.as_str())
        && tfm != "net10.0"
    {
        return Err("Unsupported .runtimeconfig.json tfm; only net10.0 is qualified.");
    }
    if let Some(probing) = opts
        .get("additionalProbingPaths")
        .and_then(|v| v.as_array())
        && !probing.is_empty()
    {
        return Err("Unsupported additionalProbingPaths in .runtimeconfig.json.");
    }
    if let Some(rf) = opts.get("rollForward").and_then(|v| v.as_str())
        && !matches!(rf, "Minor" | "LatestPatch" | "Disable")
    {
        return Err("Unsupported rollForward policy in .runtimeconfig.json.");
    }
    if let Some(cfg) = opts.get("configProperties").and_then(|v| v.as_object()) {
        for key in cfg.keys() {
            let upper = key.to_ascii_uppercase();
            if upper.contains("PROBING")
                || upper.contains("APP_PATHS")
                || upper.contains("STARTUP_HOOK")
                || upper.contains("ADDITIONAL_DEPS")
            {
                return Err("Unsupported configProperties override in .runtimeconfig.json.");
            }
        }
    }

    let mut has_netcore10 = false;
    if let Some(fw) = opts.get("framework").and_then(|v| v.as_object()) {
        let name = fw.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let ver = fw.get("version").and_then(|v| v.as_str()).unwrap_or("");
        if name == "Microsoft.NETCore.App" && ver.starts_with("10.0.") {
            has_netcore10 = true;
        }
    }
    if let Some(fws) = opts.get("frameworks").and_then(|v| v.as_array()) {
        for fw in fws {
            let name = fw.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let ver = fw.get("version").and_then(|v| v.as_str()).unwrap_or("");
            if name == "Microsoft.NETCore.App" && ver.starts_with("10.0.") {
                has_netcore10 = true;
            }
        }
    }
    if !has_netcore10 {
        return Err(
            "Only Microsoft.NETCore.App 10.0.x framework-dependent assemblies are supported.",
        );
    }
    Ok(())
}

fn is_compatible_win_x64_rid(rid: &str) -> bool {
    matches!(
        rid,
        "win-x64" | "win10-x64" | "win81-x64" | "win8-x64" | "win7-x64" | "win"
    )
}

fn validate_deps_json(bytes: &[u8]) -> Result<(String, Vec<String>), &'static str> {
    let val: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| "Invalid .deps.json.")?;
    let target_name = val
        .get("runtimeTarget")
        .and_then(|v| v.get("name"))
        .and_then(|v| v.as_str())
        .ok_or("Missing runtimeTarget.name in .deps.json.")?;

    if !target_name.starts_with(".NETCoreApp,Version=v10.0") {
        return Err(
            "Unsupported .deps.json runtimeTarget; only .NETCoreApp,Version=v10.0 is qualified.",
        );
    }
    if let Some((_, rid)) = target_name.split_once('/')
        && !is_compatible_win_x64_rid(rid)
    {
        return Err("Unsupported RID in .deps.json; only win-x64 / win is qualified.");
    }

    let targets = val
        .get("targets")
        .and_then(|v| v.as_object())
        .ok_or("Missing targets in .deps.json.")?;
    let target_map = targets
        .get(target_name)
        .and_then(|v| v.as_object())
        .ok_or("runtimeTarget entry missing from .deps.json targets.")?;

    let mut assets = Vec::new();
    for (_lib_key, lib_val) in target_map {
        let Some(lib_obj) = lib_val.as_object() else {
            continue;
        };
        for section in ["runtime", "native"] {
            if let Some(sec_obj) = lib_obj.get(section).and_then(|v| v.as_object()) {
                for asset_rel in sec_obj.keys() {
                    assets.push(asset_rel.clone());
                }
            }
        }
        if let Some(rt_targets) = lib_obj.get("runtimeTargets").and_then(|v| v.as_object()) {
            let mut matched_win64 = false;
            for (asset_rel, meta) in rt_targets {
                let rid = meta.get("rid").and_then(|v| v.as_str()).unwrap_or("");
                if is_compatible_win_x64_rid(rid) {
                    assets.push(asset_rel.clone());
                    matched_win64 = true;
                }
            }
            if !rt_targets.is_empty() && !matched_win64 {
                return Err(
                    "Library in .deps.json has runtimeTargets with no compatible win-x64 asset.",
                );
            }
        }
    }

    Ok((target_name.to_string(), assets))
}

pub struct StagedPrebuiltDotnet {
    pub staged_root: PathBuf,
    pub staged_entry_path: PathBuf,
    pub staged_runtimeconfig_path: PathBuf,
    pub staged_deps_path: PathBuf,
    pub entry_sha256: String,
    pub dependency_manifest_sha256: String,
    pub source_revision: String,
    _file_locks: Vec<File>,
    _dir_locks: Vec<File>,
    _runtime_exe_lock: Option<File>,
}

impl StagedPrebuiltDotnet {
    pub fn stage_verified(
        closure: &DotnetPrebuiltClosure,
        runtime_exe_path: Option<&Path>,
        staging_root: &Path,
    ) -> Result<Self, ConsentError> {
        if !staging_root.is_absolute() {
            return Err(ConsentError::StagingFailed);
        }
        reject_reparse_ancestors(staging_root)?;
        std::fs::create_dir_all(staging_root).map_err(|_| ConsentError::StagingFailed)?;
        reject_reparse_ancestors(staging_root)?;
        let canonical_root =
            std::fs::canonicalize(staging_root).map_err(|_| ConsentError::StagingFailed)?;

        let mut file_locks = Vec::with_capacity(closure.files.len());
        let mut dir_set: BTreeSet<PathBuf> = BTreeSet::new();
        dir_set.insert(canonical_root.clone());

        for file in &closure.files {
            let live_sha =
                sha256_hex_file(&file.abs_path).map_err(|_| ConsentError::ArtifactReadFailed)?;
            if !live_sha.eq_ignore_ascii_case(&file.sha256) {
                return Err(ConsentError::ArtifactDigestChanged);
            }
            reject_reparse_ancestors(&file.abs_path)?;
            reject_hard_links(&file.abs_path)?;

            let target = canonical_root.join(file.rel_path.replace('/', "\\"));
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|_| ConsentError::StagingFailed)?;
                reject_reparse_ancestors(parent)?;
                dir_set.insert(parent.to_path_buf());
            }

            {
                let mut out = OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&target)
                    .map_err(|_| ConsentError::StagingFailed)?;
                out.write_all(&file.bytes)
                    .map_err(|_| ConsentError::StagingFailed)?;
                out.sync_all().map_err(|_| ConsentError::StagingFailed)?;
            }
            let mut perms = std::fs::metadata(&target)
                .map_err(|_| ConsentError::StagingFailed)?
                .permissions();
            perms.set_readonly(true);
            std::fs::set_permissions(&target, perms).map_err(|_| ConsentError::StagingFailed)?;

            reject_reparse_ancestors(&target)?;
            reject_hard_links(&target)?;
            let lock = open_share_read_lock(&target)?;
            let staged_sha =
                sha256_hex_file(&target).map_err(|_| ConsentError::ArtifactReadFailed)?;
            if !staged_sha.eq_ignore_ascii_case(&file.sha256) {
                return Err(ConsentError::ArtifactDigestChanged);
            }
            file_locks.push(lock);
        }

        let mut dir_locks = Vec::new();
        for d in dir_set {
            dir_locks.push(open_directory_no_delete_lock(&d)?);
        }
        dir_locks.extend(lock_ancestor_directories(&canonical_root));

        let runtime_exe_lock = match runtime_exe_path {
            Some(exe) => {
                reject_reparse_ancestors(exe)?;
                reject_hard_links(exe)?;
                Some(open_share_read_lock(exe)?)
            }
            None => None,
        };

        Ok(Self {
            staged_entry_path: canonical_root.join(closure.entry_stage_rel_path.replace('/', "\\")),
            staged_runtimeconfig_path: canonical_root
                .join(closure.runtimeconfig_stage_rel_path.replace('/', "\\")),
            staged_deps_path: canonical_root.join(closure.deps_stage_rel_path.replace('/', "\\")),
            staged_root: canonical_root,
            entry_sha256: closure.entry_sha256.clone(),
            dependency_manifest_sha256: closure.dependency_manifest_sha256.clone(),
            source_revision: closure.source_revision.clone(),
            _file_locks: file_locks,
            _dir_locks: dir_locks,
            _runtime_exe_lock: runtime_exe_lock,
        })
    }
}

pub const PYTHON_WORKSPACE_EXECUTION_ENABLED: bool = true;
pub const EXPECTED_PYTHON_313_16_SHA256: &str =
    "31FE10B4ED82A2F960AF0EF9931F46A4B84FF286F8B6FFD9DEE098CF4F10F17F";
pub const EXPECTED_PYTHON_RUNTIME_DLLS: &[(&str, &str)] = &[
    (
        "python313.dll",
        "3B29BF9FF39BED8F660F5B935F19657F7CE7F145009851741B11364F6EBCB862",
    ),
    (
        "python3.dll",
        "A1A32B2475675E784D9B34D33D3A8F3E4AFAA563DA1FEB784B0DD69FC4D8F9DC",
    ),
    (
        "vcruntime140.dll",
        "D1F4225DF2CD877DBF130D5668A021DCE3F94118455FF5EC952061C30AFC9CE7",
    ),
    (
        "vcruntime140_1.dll",
        "A7146C08F89FE5B04541AB507CDB59FF7B44534D4BA3C668A426C6450A03434E",
    ),
];

const MAX_PYTHON_CLOSURE_FILES: usize = 32;
const MAX_PYTHON_CLOSURE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PythonWorkspaceModule {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub sha256: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PythonWorkspaceClosure {
    pub entry_rel_path: String,
    pub entry_sha256: String,
    pub dependency_manifest_sha256: String,
    pub source_revision: String,
    pub dependency_rel_paths: Vec<String>,
    pub modules: Vec<PythonWorkspaceModule>,
}

pub fn normalize_workspace_rel_py(rel: &str) -> Result<String, &'static str> {
    let trimmed = rel.trim().replace('\\', "/");
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.contains(':')
        || trimmed.contains('\0')
    {
        return Err("Entry path must be a workspace-relative .py path.");
    }
    let mut parts = Vec::new();
    for seg in trimmed.split('/') {
        if seg.is_empty()
            || seg == "."
            || seg == ".."
            || seg.eq_ignore_ascii_case("site-packages")
            || seg.eq_ignore_ascii_case("__pycache__")
        {
            return Err("Unsafe or unsupported path segment in workspace .py path.");
        }
        parts.push(seg);
    }
    let normalized = parts.join("/");
    if !normalized.to_ascii_lowercase().ends_with(".py") {
        return Err("Only explicit .py entry files are supported.");
    }
    Ok(normalized)
}

fn is_allowed_python_stdlib(top_pkg: &str) -> bool {
    matches!(
        top_pkg,
        "abc"
            | "argparse"
            | "array"
            | "base64"
            | "bisect"
            | "collections"
            | "contextlib"
            | "copy"
            | "csv"
            | "dataclasses"
            | "datetime"
            | "decimal"
            | "enum"
            | "errno"
            | "fractions"
            | "functools"
            | "hashlib"
            | "heapq"
            | "hmac"
            | "io"
            | "itertools"
            | "json"
            | "logging"
            | "math"
            | "numbers"
            | "operator"
            | "os"
            | "pathlib"
            | "platform"
            | "random"
            | "re"
            | "shutil"
            | "signal"
            | "statistics"
            | "string"
            | "struct"
            | "subprocess"
            | "sys"
            | "tempfile"
            | "textwrap"
            | "threading"
            | "time"
            | "typing"
            | "uuid"
            | "zlib"
    )
}

pub fn analyze_py_dependency_closure(
    project_root: &Path,
    entry_rel: &str,
) -> Result<PythonWorkspaceClosure, &'static str> {
    if !project_root.is_absolute() {
        return Err("Project root must be an absolute path.");
    }
    reject_reparse_ancestors(project_root).map_err(|_| "Unsafe reparse point in project root.")?;
    let canonical_root =
        std::fs::canonicalize(project_root).map_err(|_| "Project root does not exist.")?;

    let normalized_entry = normalize_workspace_rel_py(entry_rel)?;
    let mut visited: BTreeMap<String, PythonWorkspaceModule> = BTreeMap::new();
    let mut queue = vec![normalized_entry.clone()];
    let mut total_bytes = 0usize;

    while let Some(rel) = queue.pop() {
        if visited.contains_key(&rel) {
            continue;
        }
        if visited.len() >= MAX_PYTHON_CLOSURE_FILES {
            return Err("Python workspace closure exceeds maximum module count (32).");
        }
        let abs = canonical_root.join(rel.replace('/', "\\"));
        let (canonical_file, bytes, sha256) =
            read_verified_regular_file(&canonical_root, &abs, &mut total_bytes)?;
        if total_bytes > MAX_PYTHON_CLOSURE_BYTES {
            return Err("Python workspace closure exceeds maximum total size (2 MiB).");
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| "Python workspace file must be valid UTF-8.")?;

        let imports = extract_supported_py_imports(text)?;
        for imp in imports {
            if let Some(local_rel) = resolve_local_py_import(&canonical_root, &rel, &imp)?
                && !visited.contains_key(&local_rel)
            {
                queue.push(local_rel);
            }
        }
        visited.insert(
            rel.clone(),
            PythonWorkspaceModule {
                rel_path: rel,
                abs_path: canonical_file,
                sha256,
                bytes,
            },
        );
    }

    let entry = visited
        .get(&normalized_entry)
        .ok_or("Entry .py module missing from closure.")?;
    let entry_sha256 = entry.sha256.clone();

    let mut dep_rel_paths = Vec::new();
    let mut manifest_material = String::new();
    for (rel, m) in &visited {
        if rel != &normalized_entry {
            dep_rel_paths.push(rel.clone());
        }
        manifest_material.push_str(&format!("{rel}={}\n", m.sha256));
    }
    let dependency_manifest_sha256 = sha256_hex_bytes(manifest_material.as_bytes());
    let source_revision = sha256_hex_bytes(
        format!("entry={entry_sha256}\nmanifest={dependency_manifest_sha256}\n").as_bytes(),
    );

    Ok(PythonWorkspaceClosure {
        entry_rel_path: normalized_entry,
        entry_sha256,
        dependency_manifest_sha256,
        source_revision,
        dependency_rel_paths: dep_rel_paths,
        modules: visited.into_values().collect(),
    })
}

fn extract_supported_py_imports(src: &str) -> Result<Vec<String>, &'static str> {
    let mut imports = Vec::new();
    for raw_line in src.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.contains("__import__(")
            || line.contains("importlib")
            || line.contains("ctypes")
            || line.contains("cffi")
        {
            return Err(
                "Dynamic module loading or native FFI (importlib/__import__/ctypes/cffi) is not supported.",
            );
        }
        if let Some(rest) = line.strip_prefix("import ") {
            for item in rest.split(',') {
                let mod_name = item.trim().split(" as ").next().unwrap_or("").trim();
                if !mod_name.is_empty() {
                    imports.push(mod_name.to_string());
                }
            }
        } else if let Some(rest) = line.strip_prefix("from ")
            && let Some((mod_part, _)) = rest.split_once(" import ")
        {
            let mod_name = mod_part.trim();
            if !mod_name.is_empty() {
                imports.push(mod_name.to_string());
            }
        }
    }
    Ok(imports)
}

fn resolve_local_py_import(
    canonical_root: &Path,
    from_rel: &str,
    imp: &str,
) -> Result<Option<String>, &'static str> {
    if imp.starts_with('.') {
        let dots = imp.bytes().take_while(|&b| b == b'.').count();
        let rest = &imp[dots..];
        let mut stack: Vec<&str> = from_rel.split('/').collect();
        for _ in 0..dots {
            if stack.pop().is_none() {
                return Err("Relative Python import escapes project root.");
            }
        }
        if !rest.is_empty() {
            for seg in rest.split('.') {
                if seg.is_empty() {
                    return Err("Invalid relative Python import syntax.");
                }
                stack.push(seg);
            }
        }
        let rel_py = format!("{}.py", stack.join("/"));
        let candidate = canonical_root.join(rel_py.replace('/', "\\"));
        if candidate.is_file() {
            return Ok(Some(rel_py));
        }
        return Err("Relative Python module dependency does not exist.");
    }

    let top = imp.split('.').next().unwrap_or("");
    let mod_rel = format!("{}.py", imp.replace('.', "/"));
    // Check sibling/subdirectory relative to the importing script's directory first (`sys.path[0]`).
    if let Some(parent_rel) = from_rel.rsplit_once('/').map(|(d, _)| d) {
        let sibling_rel = format!("{parent_rel}/{mod_rel}");
        if canonical_root
            .join(sibling_rel.replace('/', "\\"))
            .is_file()
        {
            return Ok(Some(sibling_rel));
        }
    }
    if canonical_root.join(mod_rel.replace('/', "\\")).is_file() {
        return Ok(Some(mod_rel));
    }
    if is_allowed_python_stdlib(top) {
        return Ok(None);
    }
    Err("Unsupported third-party or unapproved Python import.")
}

pub struct StagedWorkspacePython {
    pub staged_root: PathBuf,
    pub staged_entry_path: PathBuf,
    pub entry_sha256: String,
    pub dependency_manifest_sha256: String,
    pub source_revision: String,
    _file_locks: Vec<File>,
    _dir_locks: Vec<File>,
    _runtime_exe_lock: Option<File>,
    _runtime_dll_locks: Vec<File>,
}

impl StagedWorkspacePython {
    pub fn stage_verified(
        closure: &PythonWorkspaceClosure,
        runtime_exe_path: Option<&Path>,
        staging_root: &Path,
    ) -> Result<Self, ConsentError> {
        if !staging_root.is_absolute() {
            return Err(ConsentError::StagingFailed);
        }
        reject_reparse_ancestors(staging_root)?;
        std::fs::create_dir_all(staging_root).map_err(|_| ConsentError::StagingFailed)?;
        reject_reparse_ancestors(staging_root)?;
        let canonical_root =
            std::fs::canonicalize(staging_root).map_err(|_| ConsentError::StagingFailed)?;

        let mut file_locks = Vec::with_capacity(closure.modules.len());
        let mut dir_set: BTreeSet<PathBuf> = BTreeSet::new();
        dir_set.insert(canonical_root.clone());

        for module in &closure.modules {
            let live_sha =
                sha256_hex_file(&module.abs_path).map_err(|_| ConsentError::ArtifactReadFailed)?;
            if !live_sha.eq_ignore_ascii_case(&module.sha256) {
                return Err(ConsentError::ArtifactDigestChanged);
            }
            reject_reparse_ancestors(&module.abs_path)?;
            reject_hard_links(&module.abs_path)?;

            let target = canonical_root.join(module.rel_path.replace('/', "\\"));
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|_| ConsentError::StagingFailed)?;
                reject_reparse_ancestors(parent)?;
                dir_set.insert(parent.to_path_buf());
            }
            {
                let mut out = OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&target)
                    .map_err(|_| ConsentError::StagingFailed)?;
                out.write_all(&module.bytes)
                    .map_err(|_| ConsentError::StagingFailed)?;
                out.sync_all().map_err(|_| ConsentError::StagingFailed)?;
            }
            let mut perms = std::fs::metadata(&target)
                .map_err(|_| ConsentError::StagingFailed)?
                .permissions();
            perms.set_readonly(true);
            std::fs::set_permissions(&target, perms).map_err(|_| ConsentError::StagingFailed)?;

            reject_reparse_ancestors(&target)?;
            reject_hard_links(&target)?;
            let lock = open_share_read_lock(&target)?;
            let staged_sha =
                sha256_hex_file(&target).map_err(|_| ConsentError::ArtifactReadFailed)?;
            if !staged_sha.eq_ignore_ascii_case(&module.sha256) {
                return Err(ConsentError::ArtifactDigestChanged);
            }
            file_locks.push(lock);
        }

        let mut dir_locks = Vec::new();
        for d in dir_set {
            dir_locks.push(open_directory_no_delete_lock(&d)?);
        }
        dir_locks.extend(lock_ancestor_directories(&canonical_root));

        let mut runtime_dll_locks = Vec::new();
        let runtime_exe_lock = match runtime_exe_path {
            Some(exe) => {
                reject_reparse_ancestors(exe)?;
                reject_hard_links(exe)?;
                let exe_lock = open_share_read_lock(exe)?;
                if let Some(py_dir) = exe.parent() {
                    for (dll_name, expected_sha) in EXPECTED_PYTHON_RUNTIME_DLLS {
                        let dll_path = py_dir.join(dll_name);
                        reject_reparse_ancestors(&dll_path)?;
                        reject_hard_links(&dll_path)?;
                        let actual = sha256_hex_file(&dll_path)
                            .map_err(|_| ConsentError::ArtifactReadFailed)?;
                        if !actual.eq_ignore_ascii_case(expected_sha) {
                            return Err(ConsentError::ArtifactDigestChanged);
                        }
                        runtime_dll_locks.push(open_share_read_lock(&dll_path)?);
                    }
                }
                Some(exe_lock)
            }
            None => None,
        };

        Ok(Self {
            staged_entry_path: canonical_root.join(closure.entry_rel_path.replace('/', "\\")),
            staged_root: canonical_root,
            entry_sha256: closure.entry_sha256.clone(),
            dependency_manifest_sha256: closure.dependency_manifest_sha256.clone(),
            source_revision: closure.source_revision.clone(),
            _file_locks: file_locks,
            _dir_locks: dir_locks,
            _runtime_exe_lock: runtime_exe_lock,
            _runtime_dll_locks: runtime_dll_locks,
        })
    }
}

/// Stage F1 feature gate: controlled C#/VB.NET workspace compilation.
pub const CSHARP_WORKSPACE_BUILD_ENABLED: bool = true;

/// Stage F feature gate: external DAP debugging remains inactive until Stage F authorization.
pub const EXTERNAL_DEBUGGER_ENABLED: bool = false;

/// Generate an unpredictable cryptographically random identifier with the given prefix.
pub fn generate_unpredictable_token(prefix: &str, byte_len: usize) -> Result<String, &'static str> {
    if byte_len == 0 || byte_len > 64 {
        return Err("Invalid random token byte length.");
    }
    let mut buf = vec![0u8; byte_len];
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        unsafe extern "system" {
            fn BCryptGenRandom(
                hAlgorithm: *mut std::ffi::c_void,
                pbBuffer: *mut u8,
                cbBuffer: u32,
                dwFlags: u32,
            ) -> i32;
        }
        const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status != 0 {
            return Err("Could not generate secure random identifier.");
        }
    }
    #[cfg(not(windows))]
    {
        return Err("Secure identifier generation requires Windows BCryptGenRandom.");
    }
    let mut out = String::with_capacity(prefix.len() + byte_len * 2);
    out.push_str(prefix);
    for b in buf {
        out.push_str(&format!("{b:02x}"));
    }
    Ok(out)
}

fn is_windows_reserved_device_name(stem: &str) -> bool {
    let base = stem.split('.').next().unwrap_or("").to_ascii_uppercase();
    matches!(
        base.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Validate and normalize a workspace-relative source file path.
pub fn normalize_workspace_rel_source_path(rel: &str) -> Result<String, &'static str> {
    let trimmed = rel.trim();
    if trimmed.is_empty()
        || trimmed.len() > 260
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains(':')
        || trimmed.contains('\0')
        || trimmed.chars().any(|c| c.is_control())
    {
        return Err("Invalid workspace-relative source path.");
    }
    let norm = trimmed.replace('\\', "/");
    let mut parts = Vec::new();
    for seg in norm.split('/') {
        if seg.is_empty()
            || seg == "."
            || seg == ".."
            || seg.ends_with('.')
            || seg.ends_with(' ')
            || is_windows_reserved_device_name(seg)
        {
            return Err("Invalid workspace-relative source path.");
        }
        parts.push(seg);
    }
    Ok(parts.join("/"))
}

/// Validate and normalize a workspace-relative source path against the shared
/// path-safety gauntlet, requiring the given file extension.
fn normalize_source_rel_path(
    rel: &str,
    allowed_ext: &str,
    invalid_message: &'static str,
) -> Result<String, &'static str> {
    let trimmed = rel.trim();
    if trimmed.is_empty()
        || trimmed.len() > 260
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains(':')
        || trimmed.contains('\0')
        || trimmed.contains('<')
        || trimmed.contains('>')
        || trimmed.contains('"')
        || trimmed.contains('\'')
        || trimmed.contains('&')
        || trimmed.contains(';')
        || trimmed
            .chars()
            .any(|c| c.is_control() || matches!(c, '$' | '%' | '*' | '?'))
    {
        return Err(invalid_message);
    }
    let norm = trimmed.replace('\\', "/");
    let mut parts = Vec::new();
    for seg in norm.split('/') {
        if seg.is_empty()
            || seg == "."
            || seg == ".."
            || seg.ends_with('.')
            || seg.ends_with(' ')
            || is_windows_reserved_device_name(seg)
        {
            return Err(invalid_message);
        }
        parts.push(seg);
    }
    let normalized = parts.join("/");
    if !normalized.to_ascii_lowercase().ends_with(allowed_ext) {
        return Err(invalid_message);
    }
    Ok(normalized)
}

/// Normalize a C# source relative path (`.cs` files only).
pub fn normalize_cs_rel_path(rel: &str) -> Result<String, &'static str> {
    normalize_source_rel_path(rel, ".cs", "Invalid C# source relative path.")
}

/// Normalize a VB.NET source relative path (`.vb` files only).
pub fn normalize_vb_rel_path(rel: &str) -> Result<String, &'static str> {
    normalize_source_rel_path(rel, ".vb", "Invalid VB.NET source relative path.")
}

/// Source language of a controlled workspace build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildLanguage {
    CSharp,
    Vb,
}

impl BuildLanguage {
    /// Determine the build language from a raw source relative path list.
    /// Unrecognized extensions do not influence detection (the language normalizer
    /// rejects them with the language-specific message); sets mixing `.cs` and `.vb`
    /// sources are refused.
    pub fn from_source_rel_paths(paths: &[String]) -> Result<Self, &'static str> {
        let mut has_cs = false;
        let mut has_vb = false;
        for rel in paths {
            match rel
                .rsplit('.')
                .next()
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("cs") => has_cs = true,
                Some("vb") => has_vb = true,
                _ => {}
            }
        }
        if has_cs && has_vb {
            return Err("Mixed C# and VB.NET source sets are not permitted in one build.");
        }
        if has_vb {
            Ok(Self::Vb)
        } else {
            Ok(Self::CSharp)
        }
    }

    /// Staged project file extension for this language (`.csproj` vs `.vbproj`).
    pub fn project_file_ext(self) -> &'static str {
        match self {
            Self::CSharp => "csproj",
            Self::Vb => "vbproj",
        }
    }

    /// Normalize one source relative path for this language.
    pub fn normalize_rel(self, rel: &str) -> Result<String, &'static str> {
        match self {
            Self::CSharp => normalize_cs_rel_path(rel),
            Self::Vb => normalize_vb_rel_path(rel),
        }
    }
}

/// Language-specific generator messages (static strings; the error type is `&'static str`).
fn restricted_sdk_project_messages(
    language: BuildLanguage,
) -> (&'static str, &'static str, &'static str) {
    match language {
        BuildLanguage::CSharp => (
            "At least one .cs source file is required.",
            "Too many C# source files (max 64).",
            "Duplicate C# source relative path.",
        ),
        BuildLanguage::Vb => (
            "At least one .vb source file is required.",
            "Too many VB.NET source files (max 64).",
            "Duplicate VB.NET source relative path.",
        ),
    }
}

/// Generate a backend-controlled minimal SDK project for an approved source file list
/// (`.cs` files for C# builds, `.vb` files for VB.NET builds). Callers stage the returned
/// text under the matching project file extension (`BuildLanguage::project_file_ext`).
pub fn generate_restricted_sdk_project(
    assembly_name: &str,
    source_rel_paths: &[&str],
    language: BuildLanguage,
) -> Result<String, &'static str> {
    if assembly_name.is_empty()
        || assembly_name.len() > 64
        || assembly_name.starts_with('.')
        || assembly_name.ends_with('.')
        || assembly_name.contains("..")
        || is_windows_reserved_device_name(assembly_name)
        || !assembly_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
    {
        return Err("Invalid assembly name.");
    }
    let (empty_message, too_many_message, duplicate_message) =
        restricted_sdk_project_messages(language);
    if source_rel_paths.is_empty() {
        return Err(empty_message);
    }
    if source_rel_paths.len() > 64 {
        return Err(too_many_message);
    }
    let mut seen = BTreeSet::new();
    let mut compile_items = String::new();
    for rel in source_rel_paths {
        let norm = language.normalize_rel(rel)?;
        if !seen.insert(norm.to_ascii_lowercase()) {
            return Err(duplicate_message);
        }
        compile_items.push_str(&format!("    <Compile Include=\"{}\" />\n", norm));
    }
    Ok(format!(
        "<Project Sdk=\"Microsoft.NET.Sdk\">\n\
  <PropertyGroup>\n\
    <OutputType>Exe</OutputType>\n\
    <TargetFramework>net10.0</TargetFramework>\n\
    <AssemblyName>{assembly_name}</AssemblyName>\n\
    <ImplicitUsings>disable</ImplicitUsings>\n\
    <Nullable>enable</Nullable>\n\
    <EnableDefaultCompileItems>false</EnableDefaultCompileItems>\n\
    <RestorePackagesWithLockFile>false</RestorePackagesWithLockFile>\n\
  </PropertyGroup>\n\
  <ItemGroup>\n\
{compile_items}  </ItemGroup>\n\
</Project>\n"
    ))
}

/// Validate a restricted SDK `.csproj` and surrounding project directory against unsafe MSBuild constructs.
pub fn validate_restricted_sdk_csproj_text(
    project_dir: &Path,
    csproj_text: &str,
) -> Result<(), &'static str> {
    for forbidden in [
        "Directory.Build.props",
        "Directory.Build.targets",
        "Directory.Packages.props",
        "NuGet.Config",
        "nuget.config",
        "global.json",
    ] {
        if project_dir.join(forbidden).exists() {
            return Err(
                "Inherited Directory.Build.props/targets, Directory.Packages.props, global.json, or NuGet.Config is not permitted.",
            );
        }
    }
    let lower = csproj_text.to_ascii_lowercase();
    if !lower.contains("<project sdk=\"microsoft.net.sdk\"") {
        return Err("Only explicit Microsoft.NET.Sdk projects are supported.");
    }
    for banned in [
        "<import",
        "<usingtask",
        "<analyzer",
        "<packagereference",
        "<packagedownload",
        "<projectreference",
        "<reference",
        "<exec",
        "<prebuildevent",
        "<postbuildevent",
        "<msbuild",
        "<target ",
        "<target>",
        "<additionalprobingpaths",
        "<restoresources",
        "<restoreadditionalprojectsources",
    ] {
        if lower.contains(banned) {
            return Err("Restricted C# build rejected unsafe MSBuild element.");
        }
    }
    Ok(())
}
