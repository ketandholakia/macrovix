//! Outbound context assembly and consent (`T6-04`).
//!
//! Everything that could leave the machine is collected here, bounded and
//! redacted, shown to the operator as an [`OutboundPreview`], and released only
//! as an [`ApprovedContext`] bound to exactly what was shown. Collected text is
//! untrusted data: it is carried as content and never interpreted.

use crate::redaction::Redactor;
use macrovix_protocol::ai::{ConsentDecision, ContextItem, ContextPack, ContextProvenance};
use macrovix_security::contained_existing_path;
use macrovix_vba_language::parser::parse_source;
use macrovix_workbench::git::GitDiff;
use macrovix_workbench::metadata::{MetadataSearch, SelectedMetadata};
use macrovix_workbench::revision_token_from_bytes;
use macrovix_workbench::sha256_hex;
use std::fmt;
use std::io::Read;
use std::path::Path;

/// Contract limit on items in one pack.
pub const MAX_CONTEXT_ITEMS: usize = 128;
/// Tighter than the contract's 1 MiB so one file cannot fill the pack.
pub const MAX_ITEM_BYTES: usize = 64 * 1024;
pub const MAX_PACK_BYTES: usize = 256 * 1024;
/// Larger sources are refused rather than read into memory.
const MAX_SOURCE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SOURCE_PATH_CHARS: usize = 260;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextError {
    InvalidIdentifier,
    /// Not a forward-slash, workspace-relative path without reparse points.
    InvalidPath,
    /// Looks like a key or credential file and was not explicitly approved.
    SensitivePath,
    SourceTooLarge,
    NotText,
    Unreadable,
    /// The pack is full.
    PackFull,
    /// The preview the operator saw is not the one being approved.
    PreviewMismatch,
    Rejected,
}

impl fmt::Display for ContextError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidIdentifier => "Session and pack ids must be 1..=64 bytes.",
            Self::InvalidPath => "Path is not a plain workspace-relative path.",
            Self::SensitivePath => "Sensitive file: explicit approval is required.",
            Self::SourceTooLarge => "Source is larger than 2 MiB.",
            Self::NotText => "Source is not UTF-8 text.",
            Self::Unreadable => "Source could not be read.",
            Self::PackFull => "The context pack is full.",
            Self::PreviewMismatch => "The context changed after it was previewed.",
            Self::Rejected => "Sending this context was rejected.",
        })
    }
}

impl std::error::Error for ContextError {}

/// Whether the operator has approved including a sensitive file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sensitivity {
    Refuse,
    ApprovedByOperator,
}

/// One entry exactly as it would be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextEntry {
    pub item: ContextItem,
    pub content: String,
    /// Set only for a project file sent exactly as it is on disk, so a
    /// proposal can name its revision and count its lines. A redacted or cut
    /// file has none: its lines may not match, and a hash of the whole file
    /// would describe what was withheld.
    pub revision_token: Option<String>,
}

/// File names that conventionally hold credentials.
pub fn is_sensitive_path(path: &str) -> bool {
    path.split('/').any(|segment| {
        let name = segment.to_ascii_lowercase();
        name == ".env"
            || name.starts_with(".env.")
            || name.starts_with("id_rsa")
            || name.starts_with("id_ed25519")
            || name == ".npmrc"
            || name == ".netrc"
            || name.contains("secret")
            || name.contains("credential")
            || [".pem", ".pfx", ".p12", ".key", ".snk", ".kdbx"]
                .iter()
                .any(|suffix| name.ends_with(suffix))
    })
}

pub(crate) fn valid_relative(path: &str) -> bool {
    !path.is_empty()
        && path.chars().count() <= MAX_SOURCE_PATH_CHARS
        && !path.contains(['\\', ':'])
        && !path.chars().any(char::is_control)
        && path.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                // Git internals can hold remote URLs with credentials. Windows
                // ignores trailing dots and spaces, so compare without them.
                && !segment.trim_end_matches(['.', ' ']).eq_ignore_ascii_case(".git")
                && !segment.eq_ignore_ascii_case("git~1")
        })
}

pub struct ContextBuilder<'a> {
    session_id: String,
    context_pack_id: String,
    redactor: &'a Redactor,
    entries: Vec<ContextEntry>,
    total_bytes: usize,
    truncated: bool,
}

impl<'a> ContextBuilder<'a> {
    pub fn new(
        session_id: &str,
        context_pack_id: &str,
        redactor: &'a Redactor,
    ) -> Result<Self, ContextError> {
        for id in [session_id, context_pack_id] {
            if id.is_empty() || id.len() > 64 {
                return Err(ContextError::InvalidIdentifier);
            }
        }
        Ok(Self {
            session_id: session_id.to_string(),
            context_pack_id: context_pack_id.to_string(),
            redactor,
            entries: Vec::new(),
            total_bytes: 0,
            truncated: false,
        })
    }

    /// Redacts first, then truncates, so a cut can never leave half a secret.
    fn push(
        &mut self,
        provenance: ContextProvenance,
        source_path: &str,
        content: &str,
    ) -> Result<(), ContextError> {
        let room = MAX_ITEM_BYTES.min(MAX_PACK_BYTES - self.total_bytes);
        if self.entries.len() >= MAX_CONTEXT_ITEMS || (room == 0 && !content.is_empty()) {
            self.truncated = true;
            return Err(ContextError::PackFull);
        }
        let (mut content, redacted) = self.redactor.for_context(content);
        let cut = content.len() > room;
        if cut {
            let mut end = room;
            while !content.is_char_boundary(end) {
                end -= 1;
            }
            content.truncate(end);
            self.truncated = true;
        }
        self.total_bytes += content.len();
        let whole = provenance == ContextProvenance::ProjectFile && !redacted && !cut;
        let revision_token = whole.then(|| revision_token_from_bytes(content.as_bytes()));
        self.entries.push(ContextEntry {
            revision_token,
            item: ContextItem {
                source_path: self.redactor.scrub(source_path),
                provenance: provenance_wire(provenance),
                redacted,
                byte_count: content.len() as u32,
            },
            content,
        });
        Ok(())
    }

    fn read_source(
        workspace: &Path,
        relative: &str,
        sensitivity: Sensitivity,
    ) -> Result<String, ContextError> {
        if !valid_relative(relative) {
            return Err(ContextError::InvalidPath);
        }
        let path = contained_existing_path(workspace, Path::new(relative))
            .map_err(|_| ContextError::InvalidPath)?;
        // Check the on-disk name too: an 8.3 alias hides the real one.
        let real = path.to_string_lossy().replace('\\', "/");
        let root = workspace
            .canonicalize()
            .map_err(|_| ContextError::InvalidPath)?
            .to_string_lossy()
            .replace('\\', "/");
        let inside = real
            .strip_prefix(&root)
            .unwrap_or(&real)
            .trim_start_matches('/');
        if !valid_relative(inside) {
            return Err(ContextError::InvalidPath);
        }
        if sensitivity == Sensitivity::Refuse
            && (is_sensitive_path(relative) || is_sensitive_path(inside))
        {
            return Err(ContextError::SensitivePath);
        }
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .and_then(|file| file.take(MAX_SOURCE_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|_| ContextError::Unreadable)?;
        if bytes.len() as u64 > MAX_SOURCE_BYTES {
            return Err(ContextError::SourceTooLarge);
        }
        let text = String::from_utf8(bytes).map_err(|_| ContextError::NotText)?;
        if text.contains('\0') {
            return Err(ContextError::NotText);
        }
        Ok(text)
    }

    pub fn add_project_file(
        &mut self,
        workspace: &Path,
        relative: &str,
        sensitivity: Sensitivity,
    ) -> Result<(), ContextError> {
        let text = Self::read_source(workspace, relative, sensitivity)?;
        self.push(ContextProvenance::ProjectFile, relative, &text)
    }

    /// Unsaved editor text. `relative` names the document it came from.
    pub fn add_editor_selection(
        &mut self,
        relative: &str,
        selection: &str,
        sensitivity: Sensitivity,
    ) -> Result<(), ContextError> {
        if !valid_relative(relative) {
            return Err(ContextError::InvalidPath);
        }
        if sensitivity == Sensitivity::Refuse && is_sensitive_path(relative) {
            return Err(ContextError::SensitivePath);
        }
        self.push(ContextProvenance::EditorSelection, relative, selection)
    }

    /// Parser diagnostics of a workspace file. Returns whether there were any.
    pub fn add_diagnostics(
        &mut self,
        workspace: &Path,
        relative: &str,
    ) -> Result<bool, ContextError> {
        let text = Self::read_source(workspace, relative, Sensitivity::Refuse)?;
        let lines: Vec<String> = parse_source(&text)
            .diagnostics
            .iter()
            .map(|d| {
                format!(
                    "{}:{} {:?} {}: {}",
                    d.start_line, d.start_column, d.severity, d.code, d.message
                )
            })
            .collect();
        if lines.is_empty() {
            return Ok(false);
        }
        self.push(ContextProvenance::Diagnostics, relative, &lines.join("\n"))?;
        Ok(true)
    }

    /// Staged and unstaged diffs. Sections for sensitive files are left out;
    /// the returned count says how many.
    pub fn add_git_diff(&mut self, diff: &GitDiff) -> Result<usize, ContextError> {
        let mut withheld = 0;
        for (label, text) in [("staged", &diff.staged), ("unstaged", &diff.unstaged)] {
            let (kept, dropped) = without_sensitive_sections(text);
            withheld += dropped;
            if !kept.is_empty() {
                self.push(ContextProvenance::GitDiff, label, &kept)?;
            }
        }
        Ok(withheld)
    }

    /// Recorded API members matching `query`. Only what the dataset contains is
    /// listed. Returns whether anything matched.
    pub fn add_api_members(
        &mut self,
        metadata: &SelectedMetadata,
        query: &str,
    ) -> Result<bool, ContextError> {
        if query.trim().is_empty() || query.len() > 64 || query.chars().any(char::is_control) {
            return Err(ContextError::InvalidPath);
        }
        let hits = metadata.dataset.search_members(&MetadataSearch {
            query: query.to_string(),
            type_kind: None,
            member_invocation: None,
        });
        if hits.is_empty() {
            return Ok(false);
        }
        let mut text = metadata.provenance_label();
        for hit in hits {
            text.push_str(&format!(
                "\n{}.{} {:?} parameters={}",
                hit.type_name, hit.member.name, hit.member.invocation, hit.member.parameter_count
            ));
        }
        self.push(ContextProvenance::ApiMetadata, query, &text)?;
        Ok(true)
    }

    pub fn preview(self) -> OutboundPreview {
        let pack = ContextPack {
            context_pack_id: self.context_pack_id,
            session_id: self.session_id,
            items: self.entries.iter().map(|e| e.item.clone()).collect(),
            total_bytes: self.total_bytes as u32,
            // Nothing leaves without consent, however harmless it looks.
            requires_consent: !self.entries.is_empty(),
            truncated: self.truncated,
        };
        let digest = digest(&pack, &self.entries);
        OutboundPreview {
            pack,
            entries: self.entries,
            digest,
        }
    }
}

fn provenance_wire(provenance: ContextProvenance) -> String {
    serde_json::to_value(provenance)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// Length-prefixed so that no two different packs share an encoding.
fn digest(pack: &ContextPack, entries: &[ContextEntry]) -> String {
    let mut bytes = Vec::new();
    let mut field = |value: &str| {
        bytes.extend_from_slice(&(value.len() as u64).to_le_bytes());
        bytes.extend_from_slice(value.as_bytes());
    };
    field(&pack.session_id);
    field(&pack.context_pack_id);
    for entry in entries {
        field(&entry.item.provenance);
        field(&entry.item.source_path);
        field(&entry.content);
    }
    sha256_hex(&bytes)
}

/// Drops every `diff --git` section that names a sensitive or quoted path.
fn without_sensitive_sections(diff: &str) -> (String, usize) {
    let mut kept = String::new();
    let mut dropped = 0;
    let mut keep = false;
    for line in diff.split_inclusive('\n') {
        if let Some(paths) = line.strip_prefix("diff --git ") {
            // Quoted paths are escaped by Git and cannot be judged, so they are
            // withheld. Spaces split a name into parts that are each checked.
            keep = !paths.contains('"') && !paths.split_whitespace().any(is_sensitive_path);
            if !keep {
                dropped += 1;
            }
        }
        // Text before the first header is not a recognised section.
        if keep {
            kept.push_str(line);
        }
    }
    (kept, dropped)
}

/// What the operator sees before anything is sent.
#[derive(Debug, Clone)]
pub struct OutboundPreview {
    pack: ContextPack,
    entries: Vec<ContextEntry>,
    digest: String,
}

impl OutboundPreview {
    pub fn pack(&self) -> &ContextPack {
        &self.pack
    }

    pub fn entries(&self) -> &[ContextEntry] {
        &self.entries
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// Consumes the preview, so one approval releases one send. `shown_digest`
    /// is the digest of the preview the operator actually looked at.
    pub fn decide(
        self,
        decision: ConsentDecision,
        shown_digest: &str,
    ) -> Result<ApprovedContext, ContextError> {
        if shown_digest != self.digest {
            return Err(ContextError::PreviewMismatch);
        }
        match decision {
            ConsentDecision::Approved => Ok(ApprovedContext {
                pack: self.pack,
                entries: self.entries,
            }),
            ConsentDecision::Rejected => Err(ContextError::Rejected),
        }
    }
}

/// Context the operator consented to send. Only [`OutboundPreview::decide`]
/// creates one.
#[derive(Debug)]
pub struct ApprovedContext {
    pack: ContextPack,
    entries: Vec<ContextEntry>,
}

impl ApprovedContext {
    pub fn pack(&self) -> &ContextPack {
        &self.pack
    }

    pub fn entries(&self) -> &[ContextEntry] {
        &self.entries
    }
}
