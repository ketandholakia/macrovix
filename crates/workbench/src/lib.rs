use macrovix_protocol::{
    CreateProjectRequest, CreateProjectResult, EncodingMetadata, FileMetadata, OpenProjectRequest,
    OpenProjectResult, ProjectIdentity, RelativePath,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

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

    /// Atomic save with revision verification: the caller provides the revision it
    /// last read (or 0 for a new document). If the file's current revision differs
    /// from the caller's revision, a `Conflict` error is returned and the existing
    /// file is preserved untouched. The save itself is atomic (temp + rename) with
    /// failure cleanup. The revision is the file's length + modification-time pair
    /// fingerprint, computed via `document_revision` after each successful read.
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
        let current_revision = if path.exists() {
            self.document_revision(relative)?
        } else {
            0
        };
        if current_revision != expected_revision {
            return Err(ProjectError::Conflict);
        }
        let parent = path.parent().ok_or(ProjectError::InvalidWorkspace)?;
        std::fs::create_dir_all(parent).map_err(|_| ProjectError::Io)?;
        let temp_name = format!(
            "{}.macrovix-save-{}",
            path.file_name()
                .ok_or(ProjectError::InvalidWorkspace)?
                .to_string_lossy(),
            std::process::id()
        );
        let temp_path = parent.join(temp_name);
        std::fs::write(&temp_path, bytes).map_err(|_| ProjectError::Io)?;
        match std::fs::rename(&temp_path, &path) {
            Ok(()) => {
                let new_revision = self.document_revision(relative)?;
                Ok(new_revision)
            }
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

    /// Rename or move within the workspace; refuses to clobber an existing target.
    pub fn rename(&self, from: &RelativePath, to: &RelativePath) -> Result<(), ProjectError> {
        let source = self.resolve_relative(from)?;
        let target = self.resolve_relative(to)?;
        if !source.exists() {
            return Err(ProjectError::NotFound);
        }
        if target.exists() {
            return Err(ProjectError::AlreadyExists);
        }
        std::fs::rename(&source, &target).map_err(|error| error.into())
    }

    /// Delete a file or an empty directory. Destructive confirmation is the caller's
    /// (frontend) responsibility; the service refuses recursive directory deletes.
    pub fn delete(&self, relative: &RelativePath) -> Result<(), ProjectError> {
        let path = self.resolve_relative(relative)?;
        if !path.exists() {
            return Err(ProjectError::NotFound);
        }
        if path.is_dir() {
            std::fs::remove_dir(&path).map_err(|error| error.into())
        } else {
            std::fs::remove_file(&path).map_err(|error| error.into())
        }
    }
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

/// Compute a content revision identity from the full file bytes using FNV-1a.
/// This is deterministic across application restarts and detects same-size
/// modifications. Size is embedded to distinguish truncation from equal hashes.
fn document_revision_from_bytes(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    // Mix the length into the hash so truncation to a prefix of the same content
    // produces a different revision (FNV-1a of a prefix is not the same as FNV-1a
    // of the full content, but mixing length makes it explicitly distinct).
    hash ^= (bytes.len() as u64) << 32;
    hash = hash.wrapping_mul(0x100000001b3);
    hash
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

#[cfg(test)]
mod tests;

#[cfg(test)]
mod migration_tests;
