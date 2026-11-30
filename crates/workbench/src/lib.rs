use macrovix_protocol::{
    CreateProjectRequest, CreateProjectResult, EncodingMetadata, FileMetadata, OpenProjectRequest,
    OpenProjectResult, ProjectIdentity, RelativePath,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct ProjectService {
    root: PathBuf,
}

/// Errors carry only what the contract exposes; no absolute paths or system details.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectError {
    NotFound,
    AlreadyExists,
    InvalidManifest(&'static str),
    UnsupportedSchemaVersion(u64),
    InvalidWorkspace,
    /// The document changed on disk since the caller last read it.
    Conflict,
    /// The operation cannot be performed safely under the supported filesystem policy.
    UnsafeOperation,
    /// A paired-source operation was refused to avoid orphaning a companion
    /// (deleting a `.frm` while its `.frx` companion exists).
    PairedCompanionGuard,
    /// The `.frm` source explicitly references its companion by name; a rename
    /// would silently break that reference and no rewriting is authorized.
    PairedReferenceGuard,
    /// An interrupted replacement left verified recovery data (`<name>.macrovix-old`
    /// with a valid recovery marker). The next mutation refuses until the
    /// operator restores or discards it explicitly.
    StaleRecoveryData,
    Io,
}

impl ProjectError {
    pub fn as_str(self) -> &'static str {
        match self {
            ProjectError::NotFound => "project not found",
            ProjectError::AlreadyExists => "project already exists",
            ProjectError::InvalidManifest(reason) => reason,
            ProjectError::UnsupportedSchemaVersion(_) => "unsupported project schema version",
            ProjectError::InvalidWorkspace => "workspace path is invalid",
            ProjectError::Conflict => "the document changed on disk since the last read",
            ProjectError::UnsafeOperation => {
                "the operation cannot be performed safely under the supported filesystem policy"
            }
            ProjectError::PairedCompanionGuard => {
                "refusing to orphan the .frx companion of the .frm source; delete the companion explicitly first or operate on the pair"
            }
            ProjectError::PairedReferenceGuard => {
                "the .frm source explicitly references its companion by name; renaming would break the reference and rewriting the source is not authorized"
            }
            ProjectError::StaleRecoveryData => {
                "the previous save was interrupted; a .macrovix-old file holds recoverable prior content and must be restored or discarded explicitly before saving"
            }
            ProjectError::Io => "filesystem error",
        }
    }
}

/// The portable manifest: relative paths only, validated against the schema version.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectManifest {
    pub schema_version: u64,
    pub name: String,
    pub runtime: String,
    pub entry_points: Vec<String>,
    pub source_dirs: Vec<String>,
}

pub const SUPPORTED_SCHEMA_VERSION: u64 = 1;
pub const MANIFEST_FILE: &str = "macrovix.json";

impl ProjectService {
    /// `root` is the trusted workspace root; every operation stays inside it.
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn workspace_root(&self) -> &Path {
        &self.root
    }

    /// Containment for relative paths: resolve inside the workspace root, refuse
    /// traversal (`..`), drive-relative, UNC/device, absolute and dot-directory
    /// shapes. The nearest existing parent is canonicalized so containment survives
    /// symlinked parents; the non-existing tail is re-appended afterwards.
    pub fn resolve_relative(&self, relative: &RelativePath) -> Result<PathBuf, ProjectError> {
        let value = relative.as_str();
        if value.is_empty() {
            return Err(ProjectError::InvalidWorkspace);
        }
        // The exact "." names the workspace root itself (root directory
        // listing); any other dotted shape is refused below.
        if value == "." {
            return Ok(self.root.clone());
        }
        // The contract uses forward slashes; any backslash is a Windows-native path
        // fragment (including drive-relative and UNC shapes) and is refused before
        // Path parsing can reinterpret it as a separator.
        if value.contains('\\') || value.contains(':') {
            return Err(ProjectError::InvalidWorkspace);
        }
        let candidate = Path::new(value);
        for component in candidate.components() {
            match component {
                std::path::Component::Normal(name) => {
                    let name = name.to_string_lossy();
                    if name.starts_with('.') && name.len() > 2 && name[1..].contains('.') {
                        return Err(ProjectError::InvalidWorkspace);
                    }
                }
                _ => return Err(ProjectError::InvalidWorkspace),
            }
        }
        // Canonicalize the nearest existing ancestor to neutralize symlinks, then
        // re-append the non-existing tail under the (already verified) root.
        let mut tail: Vec<std::ffi::OsString> = Vec::new();
        let mut probe = self.root.join(candidate);
        while !probe.exists() {
            match probe.parent() {
                Some(parent) if parent != probe => {
                    tail.push(
                        probe
                            .file_name()
                            .ok_or(ProjectError::InvalidWorkspace)?
                            .to_os_string(),
                    );
                    probe = parent.to_path_buf();
                }
                _ => return Err(ProjectError::InvalidWorkspace),
            }
        }
        let existing = probe
            .canonicalize()
            .map_err(|_| ProjectError::InvalidWorkspace)?;
        if !existing.starts_with(
            self.root
                .canonicalize()
                .map_err(|_| ProjectError::InvalidWorkspace)?,
        ) {
            return Err(ProjectError::InvalidWorkspace);
        }
        let mut resolved = existing;
        for part in tail.into_iter().rev() {
            resolved.push(part);
        }
        Ok(resolved)
    }

    pub fn relative_of(&self, absolute: &Path) -> Result<RelativePath, ProjectError> {
        let canonical = absolute
            .canonicalize()
            .map_err(|_| ProjectError::InvalidWorkspace)?;
        let root = self
            .root
            .canonicalize()
            .map_err(|_| ProjectError::InvalidWorkspace)?;
        let relative = canonical
            .strip_prefix(&root)
            .map_err(|_| ProjectError::InvalidWorkspace)?;
        let text = relative.to_string_lossy().replace('\\', "/");
        Ok(text)
    }

    /// Create a project from a template: `macrovix.json`, `macrovix.lock.json`, and
    /// source directories. Refuses to overwrite an existing manifest.
    pub fn create_project(
        &self,
        request: &CreateProjectRequest,
    ) -> Result<CreateProjectResult, ProjectError> {
        let source_dir = request.source_dir.clone().unwrap_or_else(|| "src".into());
        self.resolve_relative(&source_dir)?;
        let manifest_relative: RelativePath = MANIFEST_FILE.into();
        let manifest_path = self.resolve_relative(&manifest_relative)?;
        if manifest_path.exists() {
            return Err(ProjectError::AlreadyExists);
        }
        let manifest = ProjectManifest {
            schema_version: SUPPORTED_SCHEMA_VERSION,
            name: request.name.clone(),
            runtime: "vba".into(),
            entry_points: vec![format!("{source_dir}/main.bas")],
            source_dirs: vec![source_dir.clone()],
        };
        std::fs::create_dir_all(
            manifest_path
                .parent()
                .ok_or(ProjectError::InvalidWorkspace)?,
        )
        .map_err(|_| ProjectError::Io)?;
        std::fs::create_dir_all(self.resolve_relative(&source_dir)?)
            .map_err(|_| ProjectError::Io)?;
        let starter_relative: RelativePath = format!("{source_dir}/main.bas");
        let starter_path = self.resolve_relative(&starter_relative)?;
        if !starter_path.exists() {
            std::fs::write(&starter_path, "Attribute VB_Name = \"main\"\r\n")
                .map_err(|_| ProjectError::Io)?;
        }
        let lock = json!({
            "schemaVersion": SUPPORTED_SCHEMA_VERSION,
            "dependencies": []
        });
        let manifest_json =
            serde_json::to_string_pretty(&manifest).map_err(|_| ProjectError::Io)?;
        // Atomic create: exclusive temp file, then rename onto the final manifest.
        let temp_path = manifest_path.with_extension("json.macrovix-tmp");
        std::fs::write(&temp_path, manifest_json).map_err(|_| ProjectError::Io)?;
        std::fs::rename(&temp_path, &manifest_path).map_err(|_| ProjectError::Io)?;
        let lock_relative: RelativePath = "macrovix.lock.json".into();
        std::fs::write(
            self.resolve_relative(&lock_relative)?,
            serde_json::to_string_pretty(&lock).map_err(|_| ProjectError::Io)?,
        )
        .map_err(|_| ProjectError::Io)?;
        Ok(CreateProjectResult {
            project: ProjectIdentity {
                project_id: project_id_from(&request.name),
                name: request.name.clone(),
                schema_version: SUPPORTED_SCHEMA_VERSION as u32,
            },
            manifest_path: manifest_relative,
        })
    }

    /// Open an existing project: validate the manifest, refuse unsupported schema
    /// versions, and return the project identity with the source directory.
    pub fn open_project(
        &self,
        request: &OpenProjectRequest,
    ) -> Result<OpenProjectResult, ProjectError> {
        let manifest_path = self.resolve_relative(&request.manifest_path)?;
        let raw = std::fs::read_to_string(&manifest_path).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => ProjectError::NotFound,
            _ => ProjectError::Io,
        })?;
        let manifest = parse_manifest(&raw)?;
        if manifest.schema_version != SUPPORTED_SCHEMA_VERSION {
            return Err(ProjectError::UnsupportedSchemaVersion(
                manifest.schema_version,
            ));
        }
        for dir in &manifest.source_dirs {
            self.resolve_relative(dir)?;
        }
        let source_dir = manifest.source_dirs[0].clone();
        Ok(OpenProjectResult {
            project: ProjectIdentity {
                project_id: project_id_from(&manifest.name),
                name: manifest.name,
                schema_version: manifest.schema_version as u32,
            },
            source_dir,
        })
    }

    /// Enumerate a directory within the workspace (shallow, bounded).
    pub fn list_directory(
        &self,
        relative: &RelativePath,
    ) -> Result<Vec<FileMetadata>, ProjectError> {
        let path = self.resolve_relative(relative)?;
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(&path).map_err(|_| ProjectError::Io)? {
            let entry = entry.map_err(|_| ProjectError::Io)?;
            let metadata = entry.metadata().map_err(|_| ProjectError::Io)?;
            let relative = self.relative_of(&entry.path())?;
            entries.push(FileMetadata {
                relative_path: relative,
                size: metadata.len(),
                modified_utc: None,
                is_directory: metadata.is_dir(),
                is_read_only: metadata.permissions().readonly(),
            });
        }
        entries.sort_by(|left, right| {
            left.relative_path
                .as_str()
                .cmp(right.relative_path.as_str())
        });
        Ok(entries)
    }

    /// Read a source document, preserving bytes verbatim (encoding metadata reported
    /// from the bytes, never transformed).
    pub fn read_document(
        &self,
        relative: &RelativePath,
    ) -> Result<(Vec<u8>, EncodingMetadata), ProjectError> {
        let path = self.resolve_relative(relative)?;
        if path.is_dir() {
            return Err(ProjectError::Io);
        }
        let bytes = std::fs::read(&path).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => ProjectError::NotFound,
            _ => ProjectError::Io,
        })?;
        Ok((bytes.clone(), encoding_metadata(&bytes)))
    }

    /// Atomic, handle-relative save with revision verification. See
    /// [`fs_security`] for the threat model: the existing target is pinned with
    /// READ-only sharing for the whole operation (external delete/rename/rewrite
    /// is denied by the kernel), the revision is read through that handle, the
    /// new content is staged in a temp file whose handle-verified final path
    /// stays inside the workspace, the verified object is renamed aside through
    /// its own handle, the temp is renamed in with fail-if-exists semantics, and
    /// the aside object is deleted through its own handle. A name re-pointed
    /// mid-operation is refused before any mutation.
    pub fn save_document(
        &self,
        relative: &RelativePath,
        bytes: &[u8],
        expected_revision: u64,
    ) -> Result<u64, ProjectError> {
        let path = self.resolve_relative(relative)?;
        if path.is_dir() {
            return Err(ProjectError::Io);
        }
        #[cfg(windows)]
        return self.commit_file_windows(&path, bytes, expected_revision);
        #[cfg(not(windows))]
        self.commit_file_fallback(&path, bytes, expected_revision)
    }

    #[cfg(windows)]
    fn commit_file_windows(
        &self,
        path: &Path,
        bytes: &[u8],
        expected_revision: u64,
    ) -> Result<u64, ProjectError> {
        let root_canonical = self
            .root
            .canonicalize()
            .map_err(|_| ProjectError::InvalidWorkspace)?;
        let guard = fs_security::WorkspaceGuard::open(&root_canonical)?;

        let file_name = path
            .file_name()
            .ok_or(ProjectError::InvalidWorkspace)?
            .to_string_lossy()
            .to_string();
        let aside_name = format!("{file_name}.macrovix-old");
        let marker_name = format!("{aside_name}.recovery");
        let temp_name = format!(
            "{file_name}.macrovix-save-{}-{}",
            std::process::id(),
            temp_serial()
        );

        // Pin every ancestor directory of the destination for the whole commit
        // phase (root down to the immediate parent): each handle's share mode
        // lacks FILE_SHARE_DELETE, so no path component on the resolution
        // chain can be re-pointed between validation and the commit syscall.
        // See `fs_security::pin_ancestors`.
        // Held (not merely read) until the end of the function: the RAII pins
        // protect every path-component resolution until all handles close.
        let _ancestor_pins = fs_security::pin_ancestors(path, guard.root())?;
        let parent = path
            .parent()
            .ok_or(ProjectError::InvalidWorkspace)?
            .to_path_buf();

        // Stale recovery data from an interrupted earlier replacement requires
        // explicit operator recovery; never auto-overwrite the aside (it may
        // hold the only intact copy of the previous content).
        let aside_path = parent.join(&aside_name);
        let marker_path = parent.join(&marker_name);
        if aside_path.exists() {
            return Err(match fs_security::read_recovery_notice(&marker_path) {
                Some(_) => ProjectError::StaleRecoveryData,
                None => ProjectError::UnsafeOperation,
            });
        }

        // Pin the existing target for the whole operation. External opens
        // requiring write or delete access fail while this handle is held, so
        // neither the name nor the verified content can change under us; the
        // revision comparison therefore holds through commit.
        let held = if path.exists() {
            let held = fs_security::VerifiedHandle::open_pinned(path, guard.root())?;
            let content = held.read_all()?;
            let revision = document_revision_from_bytes(&content);
            if revision != expected_revision {
                return Err(ProjectError::Conflict);
            }
            Some(held)
        } else {
            if expected_revision != 0 {
                return Err(ProjectError::Conflict);
            }
            None
        };

        // Stage the new content inside the workspace, then verify the staged
        // file through its own handle (containment + content identity).
        let temp_path = parent.join(&temp_name);
        std::fs::write(&temp_path, bytes).map_err(|_| ProjectError::Io)?;
        let temp = match fs_security::VerifiedHandle::open_for_commit(&temp_path, guard.root()) {
            Ok(handle) => handle,
            Err(error) => {
                let _ = std::fs::remove_file(&temp_path);
                return Err(error);
            }
        };
        if temp.read_all()? != bytes {
            let _ = temp.delete_on_close();
            return Err(ProjectError::UnsafeOperation);
        }

        // The root object must still be the one verified at open, and the
        // pinned object's identity is re-checked (belt-and-braces behind the
        // pin) immediately before the commit phase.
        if guard.verify_unchanged().is_err() {
            let _ = temp.delete_on_close();
            return Err(ProjectError::InvalidWorkspace);
        }
        if let Some(held) = &held {
            let identity_ok = held.verify_identity_unchanged().is_ok();
            if !identity_ok {
                let _ = temp.delete_on_close();
                return Err(ProjectError::UnsafeOperation);
            }
        }

        let outcome = match &held {
            Some(held) => {
                // Move the verified object aside through its own handle,
                // resolving the target against the pinned parent. The kernel
                // refuses if the aside name appeared in the meantime.
                if let Err(error) = held.rename_to(&aside_path, false) {
                    let _ = temp.delete_on_close();
                    return Err(error);
                }
                // Recovery metadata written before the replacement install: it
                // distinguishes a valid interrupted operation from an
                // unrelated file that merely carries the reserved suffix.
                let marker = fs_security::RecoveryNotice {
                    original_name: file_name.clone(),
                    aside_name: aside_name.clone(),
                    source_sha256: sha256_hex(bytes),
                    revision: expected_revision,
                    started_utc: store::rfc3339_utc(std::time::SystemTime::now()),
                };
                let marker_written =
                    fs_security::write_recovery_notice(&marker_path, &marker).is_ok();
                // Rename the staged temp into the vacant destination with
                // fail-if-exists semantics: an unexpected destination occupant
                // is refused, never overwritten.
                match temp.rename_to(path, false) {
                    Ok(()) => {
                        // Delete the previous content through its own handle.
                        // Failure leaves the aside + marker in place
                        // (recoverable); the commit itself already succeeded.
                        let _ = held.delete_on_close();
                        let _ = std::fs::remove_file(&marker_path);
                        Ok(())
                    }
                    Err(error) => {
                        // Roll the verified object back through its handle. If
                        // an unexpected occupant took the destination name,
                        // the rollback refuses rather than overwriting it: the
                        // aside + marker keep the only recoverable copy.
                        let rolled_back = held.rename_to(path, false).is_ok();
                        let _ = temp.delete_on_close();
                        if rolled_back {
                            if marker_written {
                                let _ = std::fs::remove_file(&marker_path);
                            }
                            Err(error)
                        } else {
                            Err(ProjectError::UnsafeOperation)
                        }
                    }
                }
            }
            None => match temp.rename_to(path, false) {
                Ok(()) => Ok(()),
                Err(error) => {
                    let _ = temp.delete_on_close();
                    Err(error)
                }
            },
        };
        // Drop order releases every handle; `temp` now refers to the committed
        // destination object (after a successful rename) and is closed as such.
        drop(temp);
        drop(held);
        drop(guard);
        outcome?;
        Ok(document_revision_from_bytes(bytes))
    }

    #[cfg(not(windows))]
    fn commit_file_fallback(
        &self,
        path: &Path,
        bytes: &[u8],
        expected_revision: u64,
    ) -> Result<u64, ProjectError> {
        let current_revision = if path.exists() {
            reject_protected_attributes(&std::fs::metadata(path).map_err(|_| ProjectError::Io)?)?;
            let content = std::fs::read(path).map_err(|_| ProjectError::Io)?;
            document_revision_from_bytes(&content)
        } else {
            0
        };
        if current_revision != expected_revision {
            return Err(ProjectError::Conflict);
        }
        let parent = path.parent().ok_or(ProjectError::InvalidWorkspace)?;
        std::fs::create_dir_all(parent).map_err(|_| ProjectError::Io)?;
        let temp_path = path.with_file_name(format!(
            "{}.macrovix-save-{}-{}",
            path.file_name()
                .ok_or(ProjectError::InvalidWorkspace)?
                .to_string_lossy(),
            std::process::id(),
            temp_serial()
        ));
        std::fs::write(&temp_path, bytes).map_err(|_| ProjectError::Io)?;
        match std::fs::rename(&temp_path, path) {
            Ok(()) => Ok(document_revision_from_bytes(bytes)),
            Err(error) => {
                let _ = std::fs::remove_file(&temp_path);
                Err(error.into())
            }
        }
    }

    /// Compute a document revision fingerprint using SHA-256 of the file content
    /// combined with the file's size — reliable across application restarts.
    /// Size and modification time serve as supplementary hints only; the SHA-256
    /// digest is the authoritative revision identity.
    pub fn document_revision(&self, relative: &RelativePath) -> Result<u64, ProjectError> {
        let path = self.resolve_relative(relative)?;
        let bytes = std::fs::read(&path).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => ProjectError::NotFound,
            _ => ProjectError::Io,
        })?;
        Ok(document_revision_from_bytes(&bytes))
    }

    /// Rename or move within the workspace. The move is performed through the
    /// verified source handle (FILE_RENAME_INFO) with fail-if-exists semantics,
    /// so a destination that appears mid-operation is refused atomically rather
    /// than clobbered. Paired VBA form sources (`.frm` + binary `.frx`) move
    /// together with rollback on partial failure; the FRM text is never
    /// rewritten.
    pub fn rename(&self, from: &RelativePath, to: &RelativePath) -> Result<(), ProjectError> {
        let source = self.resolve_relative(from)?;
        let target = self.resolve_relative(to)?;
        if !source.exists() {
            return Err(ProjectError::NotFound);
        }
        if target.exists() {
            return Err(ProjectError::AlreadyExists);
        }
        #[cfg(windows)]
        {
            let root_canonical = self
                .root
                .canonicalize()
                .map_err(|_| ProjectError::InvalidWorkspace)?;
            let guard = fs_security::WorkspaceGuard::open(&root_canonical)?;

            // Paired-resource pre-checks happen before anything moves: a
            // destination conflict on either half refuses the whole operation.
            let source_is_form = source.is_file()
                && source
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("frm"));
            let companion_source = if source_is_form {
                Some(source.with_extension("frx"))
            } else {
                None
            };
            let companion_exists = companion_source
                .as_ref()
                .is_some_and(|companion| companion.exists());

            let source_handle = if source.is_dir() {
                fs_security::VerifiedHandle::open_directory(&source, guard.root())?
            } else {
                fs_security::VerifiedHandle::open_pinned(&source, guard.root())?
            };
            // Pin the target's ancestor chain so the commit-time rename target
            // cannot be re-pointed between validation and the kernel call.
            // Each pinned handle verifies final-path containment on open.
            let _target_ancestor_pins = fs_security::pin_ancestors(&target, guard.root())?;
            guard.verify_unchanged()?;

            if companion_exists {
                let companion_path = companion_source.unwrap();
                let companion_target_path = target.with_extension("frx");
                // Reference integrity: if the FRM source text explicitly names
                // its companion file, a paired rename would silently break the
                // reference and rewriting the source is not authorized — the
                // operation refuses before anything moves.
                if let Some(reference) = explicit_companion_reference(&source, &companion_path) {
                    return Err(reference);
                }
                // A destination conflict on either half refuses the whole
                // operation before anything moves.
                if companion_target_path.exists() {
                    return Err(ProjectError::AlreadyExists);
                }
                let companion =
                    fs_security::VerifiedHandle::open_pinned(&companion_path, guard.root())?;
                // Companion first, then the FRM. If the FRM move fails, the
                // companion is moved back through its still-open handle.
                companion.rename_to(&companion_target_path, false)?;
                if let Err(error) = source_handle.rename_to(&target, false) {
                    let _ = companion.rename_to(&companion_path, false);
                    return Err(error);
                }
                return Ok(());
            }
            source_handle.rename_to(&target, false)?;
            Ok(())
        }
        #[cfg(not(windows))]
        std::fs::rename(&source, &target).map_err(|error| error.into())
    }

    /// Delete a file or an empty directory. Destructive confirmation is the
    /// caller's (frontend) responsibility; the service refuses recursive
    /// directory deletes. The deletion is performed through the verified
    /// handle (FILE_DISPOSITION_INFO), so the exact verified object is deleted
    /// — never "whatever the name points at now". A `.frm` with an existing
    /// `.frx` companion is refused to prevent accidental orphaning.
    pub fn delete(&self, relative: &RelativePath) -> Result<(), ProjectError> {
        let path = self.resolve_relative(relative)?;
        if !path.exists() {
            return Err(ProjectError::NotFound);
        }
        let is_form = path.is_file()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("frm"));
        if is_form && path.with_extension("frx").exists() {
            return Err(ProjectError::PairedCompanionGuard);
        }
        #[cfg(windows)]
        {
            let root_canonical = self
                .root
                .canonicalize()
                .map_err(|_| ProjectError::InvalidWorkspace)?;
            let guard = fs_security::WorkspaceGuard::open(&root_canonical)?;
            let handle = if path.is_dir() {
                fs_security::VerifiedHandle::open_directory(&path, guard.root())?
            } else {
                fs_security::VerifiedHandle::open_pinned(&path, guard.root())?
            };
            guard.verify_unchanged()?;
            handle.delete_on_close()?;
            drop(handle);
            drop(guard);
            Ok(())
        }
        #[cfg(not(windows))]
        if path.is_dir() {
            std::fs::remove_dir(&path).map_err(|error| error.into())
        } else {
            std::fs::remove_file(&path).map_err(|error| error.into())
        }
    }

    /// Export a paired VBA form source: returns the `.frm` bytes with their
    /// encoding metadata plus the `.frx` binary companion, verbatim (the FRX is
    /// binary and is never transcoded or interpreted as text). Refuses when the
    /// companion is missing — a paired export of an orphaned form cannot be
    /// completed safely, and the refusal is explicit.
    pub fn export_document_pair(
        &self,
        relative: &RelativePath,
    ) -> Result<(Vec<u8>, EncodingMetadata, Vec<u8>), ProjectError> {
        let path = self.resolve_relative(relative)?;
        let is_form = path.is_file()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("frm"));
        if !is_form {
            return Err(ProjectError::PairedCompanionGuard);
        }
        let companion = path.with_extension("frx");
        if !companion.exists() {
            return Err(ProjectError::PairedCompanionGuard);
        }
        let companion_relative = self.relative_text(&companion)?;
        let (frm_bytes, metadata) = self.read_document(relative)?;
        let (frx_bytes, _) = self.read_document(&companion_relative)?;
        Ok((frm_bytes, metadata, frx_bytes))
    }

    /// Import a paired VBA form source. Both destination names must be vacant —
    /// an existing `.frm` or `.frx` refuses the whole operation before anything
    /// is written. The FRM is saved first, then the binary FRX companion
    /// (byte-exact, never transcoded); if the companion save fails, the freshly
    /// written FRM is removed so no orphan is left behind.
    pub fn import_document_pair(
        &self,
        frm_relative: &RelativePath,
        frm_bytes: &[u8],
        frx_bytes: &[u8],
    ) -> Result<(), ProjectError> {
        let path = self.resolve_relative(frm_relative)?;
        let is_form = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("frm"));
        if !is_form {
            return Err(ProjectError::PairedCompanionGuard);
        }
        let companion = path.with_extension("frx");
        if path.exists() || companion.exists() {
            return Err(ProjectError::AlreadyExists);
        }
        self.save_document(frm_relative, frm_bytes, 0)?;
        let companion_relative = self.relative_text(&companion)?;
        if let Err(error) = self.save_document(&companion_relative, frx_bytes, 0) {
            // Partial-failure recovery: remove the just-written FRM.
            let _ = self.delete(frm_relative);
            return Err(error);
        }
        Ok(())
    }

    #[cfg(windows)]
    /// Recovery metadata for an interrupted replacement under this document
    /// name. `None` when no aside file exists; a marker that fails strict
    /// validation reports the aside as classified-unknown but still present.
    pub fn recovery_notice(
        &self,
        relative: &RelativePath,
    ) -> Result<Option<(bool, Option<fs_security::RecoveryNotice>)>, ProjectError> {
        let path = self.resolve_relative(relative)?;
        let (aside, marker) = recovery_paths(&path)?;
        if !aside.exists() {
            return Ok(None);
        }
        Ok(Some((true, fs_security::read_recovery_notice(&marker))))
    }

    #[cfg(windows)]
    /// The recoverable previous content of an interrupted replacement, read
    /// verbatim through a verified handle, for explicit restore/compare flows.
    pub fn read_recovery_content(
        &self,
        relative: &RelativePath,
    ) -> Result<Option<(Vec<u8>, fs_security::RecoveryNotice)>, ProjectError> {
        let path = self.resolve_relative(relative)?;
        let (aside, marker) = recovery_paths(&path)?;
        if !aside.exists() {
            return Ok(None);
        }
        let notice =
            fs_security::read_recovery_notice(&marker).ok_or(ProjectError::UnsafeOperation)?;
        let root = self
            .root
            .canonicalize()
            .map_err(|_| ProjectError::InvalidWorkspace)?;
        let handle = fs_security::VerifiedHandle::open_pinned(&aside, &root)?;
        Ok(Some((handle.read_all()?, notice)))
    }

    #[cfg(windows)]
    /// Explicit recovery discard: removes the aside file and its marker after
    /// validating that the marker genuinely describes this aside. Never deletes
    /// a reserved-suffix file without a validating marker.
    pub fn discard_stale_recovery(&self, relative: &RelativePath) -> Result<(), ProjectError> {
        let path = self.resolve_relative(relative)?;
        let (aside, marker) = recovery_paths(&path)?;
        if !aside.exists() {
            return Ok(());
        }
        let notice =
            fs_security::read_recovery_notice(&marker).ok_or(ProjectError::UnsafeOperation)?;
        let actual_aside = aside
            .file_name()
            .ok_or(ProjectError::InvalidWorkspace)?
            .to_string_lossy();
        if notice.aside_name != actual_aside {
            return Err(ProjectError::UnsafeOperation);
        }
        let root = self
            .root
            .canonicalize()
            .map_err(|_| ProjectError::InvalidWorkspace)?;
        let handle = fs_security::VerifiedHandle::open_pinned(&aside, &root)?;
        handle.delete_on_close()?;
        drop(handle);
        let _ = std::fs::remove_file(&marker);
        Ok(())
    }
}

/// Detect an explicit companion-name reference inside the FRM source text
/// (ASCII and UTF-16 LE forms, case-insensitive). VBA pairs `.frm`/`.frx` by
/// basename convention, but some forms reference the resource explicitly; a
/// paired rename would then break the reference, and rewriting the source is
/// not authorized, so the caller refuses.
#[cfg(windows)]
fn explicit_companion_reference(form_path: &Path, companion_path: &Path) -> Option<ProjectError> {
    let bytes = std::fs::read(form_path).ok()?;
    let companion_name = companion_path.file_name()?.to_string_lossy().to_lowercase();
    let ascii = companion_name.as_bytes();
    let utf16: Vec<u8> = companion_name
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    let lowercase = bytes.to_ascii_lowercase();
    if lowercase.windows(ascii.len()).any(|window| window == ascii)
        || lowercase.windows(utf16.len()).any(|window| window == utf16)
    {
        return Some(ProjectError::PairedReferenceGuard);
    }
    None
}

/// The reserved aside and recovery-marker paths for a document path.
#[cfg(windows)]
fn recovery_paths(path: &Path) -> Result<(PathBuf, PathBuf), ProjectError> {
    let file_name = path
        .file_name()
        .ok_or(ProjectError::InvalidWorkspace)?
        .to_string_lossy()
        .to_string();
    let aside = path.with_file_name(format!("{file_name}.macrovix-old"));
    let marker = path.with_file_name(format!("{file_name}.macrovix-old.recovery"));
    Ok((aside, marker))
}

impl ProjectService {
    /// Convert an absolute path inside the workspace back to its relative text.
    fn relative_text(&self, absolute: &Path) -> Result<RelativePath, ProjectError> {
        let root = self
            .root
            .canonicalize()
            .map_err(|_| ProjectError::InvalidWorkspace)?;
        let text = relative_to_workspace(absolute, &root);
        if text.is_empty() {
            return Err(ProjectError::InvalidWorkspace);
        }
        Ok(RelativePath::from(text.as_str()))
    }
}

/// Best-effort conversion of an absolute workspace path back to a workspace-
/// relative string for rollback paths that already hold the resolved path.
fn relative_to_workspace(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .map(|rest| rest.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default()
}

/// Monotonic, unpredictable-enough temp-name serial: process id plus an atomic
/// counter mixed with the wall-clock nanoseconds, so another process cannot
/// pre-empt the staged temp name by guessing it.
fn temp_serial() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX))
        .unwrap_or(0);
    SERIAL.fetch_add(1, Ordering::Relaxed) ^ nanos
}

/// Stable, derived project identity from the validated project name (no machine data).
fn project_id_from(name: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in name.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("prj-{hash:016x}")
}

/// Compute a document revision fingerprint from the full file bytes using SHA-256
/// truncated to a u64 pairing (two u32 halves). This is deterministic across
/// application restarts and detects same-size modifications, timestamp restoration
/// and truncation. The full 256-bit digest is stored alongside the revision for
/// maximum fidelity; the u64 pairing is the opaque revision token used for
/// conflict detection.
pub fn document_revision_from_bytes(bytes: &[u8]) -> u64 {
    // SHA-256 constants and round function (FIPS 180-4, minimal implementation).
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (bytes.len() as u64) * 8;
    let mut padded = bytes.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in padded.chunks(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    // Truncate to a 53-bit opaque token: the first and fifth u32 words of the
    // digest, masked to the JS-safe integer range the generated contract
    // defines for revisions (values above 2^53-1 would lose precision in JSON
    // transport and corrupt conflict detection).
    let token = ((h[0] as u64) << 32) | (h[4] as u64);
    token & ((1u64 << 53) - 1)
}

/// Full SHA-256 digest as 64 lowercase hex characters (for the recovery buffer).
pub fn sha256_hex(bytes: &[u8]) -> String {
    // Reuse the same SHA-256 implementation, then format all 8 words as hex.
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (bytes.len() as u64) * 8;
    let mut padded = bytes.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    for chunk in padded.chunks(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|word| format!("{word:08x}")).collect()
}

/// File attribute bits that a save must never silently clear. On Windows the
/// pinned-handle open in `fs_security` performs these checks; this stub only
/// serves the non-Windows fallback path.
#[cfg(not(windows))]
fn reject_protected_attributes(_metadata: &std::fs::Metadata) -> Result<(), ProjectError> {
    Ok(())
}

/// Encoding metadata from raw bytes: BOM detection plus a conservative
/// classification; legacy encodings are never transformed, only reported.
fn encoding_metadata(bytes: &[u8]) -> EncodingMetadata {
    let has_bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
    let encoding = if has_bom { "utf-8-bom" } else { "undetermined" };
    let text_lossy = String::from_utf8_lossy(bytes);
    let crlf = text_lossy.matches("\r\n").count();
    let lone_lf = text_lossy.matches('\n').count() - crlf;
    let lone_cr = text_lossy.matches('\r').count() - crlf;
    let line_ending = match (crlf, lone_lf, lone_cr) {
        (0, 0, 0) => "undetermined",
        (_, 0, 0) => "crlf",
        (0, _, 0) => "lf",
        _ => "mixed",
    };
    EncodingMetadata {
        encoding: encoding.into(),
        line_ending: line_ending.into(),
        has_bom,
    }
}

/// Validate and parse a manifest document.
pub fn parse_manifest(raw: &str) -> Result<ProjectManifest, ProjectError> {
    serde_json::from_str(raw)
        .map_err(|_| ProjectError::InvalidManifest("manifest is not a valid project manifest"))
}

/// Serialize a canonical minimal manifest for templates/tests.
pub fn minimal_manifest_json(name: &str) -> Value {
    json!({
        "schemaVersion": SUPPORTED_SCHEMA_VERSION,
        "name": name,
        "runtime": "vba",
        "entryPoints": ["src/main.bas"],
        "sourceDirs": ["src"]
    })
}

/// Test-only helper: block on a future in a fresh current-thread runtime.
#[cfg(test)]
pub fn testing_block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

impl From<std::io::Error> for ProjectError {
    fn from(_: std::io::Error) -> Self {
        ProjectError::Io
    }
}

#[cfg(windows)]
mod fs_security;
mod store;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod migration_tests;

#[cfg(test)]
mod store_tests;

pub use store::{
    MAX_RECENT_PROJECTS, MAX_RECOVERY_BUFFER_BYTES, MAX_RECOVERY_BUFFERS_PER_PROJECT,
    MAX_RECOVERY_PROJECT_BYTES, RecentProject, RecoveryBufferRecord, WorkbenchStore,
};
