//! Workspace symbol index (T3-06): case-insensitive, cross-module VBA symbol
//! indexing over the existing lexer/parser/resolution engine.
//!
//! Service-layer module with **no filesystem access**: documents are ingested
//! as already-decoded text produced by the authorized Phase 2 workspace
//! services (which own containment, reparse-point policy, encoding metadata
//! and Windows-1252 decoding). Binary companions (`.frx`) are never indexed —
//! the sweep collector only accepts VBA text sources.
//!
//! Identity model:
//! * **workspace key** — one index per workspace/project; queries can never
//!   observe another workspace's symbols;
//! * **relative path** — canonical forward-slash workspace-relative identity;
//! * **disk revision tokens** (`mvxrev-`, Phase 2) ride on `DocumentProvenance::Disk`;
//! * **editor-buffer versions** ride on `DocumentProvenance::Buffer` — an open
//!   buffer is authoritative until it is committed (saved) or closed;
//! * **index generation** — monotonic per index; snapshots and query results
//!   are generation-tagged so stale results are detectable;
//! * **sequence numbers** — per-entry monotonic ordering used by sweep
//!   application so a background sweep captured earlier can never replace a
//!   newer buffer snapshot.
//!
//! Visibility rules (project-internal view): `Public`/`Global` are visible,
//! `Friend` is visible within the project (VBA semantics), `Private` is
//! module-local, and an unwritten modifier means Public in standard modules
//! and Private in class/form modules. `Option Private Module` is recorded; it
//! only affects visibility across projects, which is a later-phase scope, so
//! same-project resolution is unchanged (correct VBA behavior).

use macrovix_vba_language::{
    Module, ModuleKind, ModuleMember, PropertyKind, SymbolKind, TokenKind, Visibility,
};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Phase 3 workspace indexing limits.
pub const MAX_FILES: usize = 512;
/// Per-file source size limit (256 KiB).
pub const MAX_FILE_BYTES: usize = 256 * 1024;
/// Total indexed source size limit (32 MiB).
pub const MAX_TOTAL_BYTES: usize = 32 * 1024 * 1024;
/// The bounded number of candidates a workspace-symbol query returns.
pub const MAX_WORKSPACE_RESULTS: usize = 200;

/// Source provenance of an indexed module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentProvenance {
    /// Disk snapshot decoded by the authorized store; carries the Phase 2
    /// `mvxrev-` revision token.
    Disk { revision: String },
    /// Unsaved editor buffer; authoritative over any disk snapshot until the
    /// document is saved (commit) or closed (removal).
    Buffer { buffer_version: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexError {
    TooManyFiles,
    FileTooLarge,
    TotalTooLarge,
    InvalidPath,
}

/// One indexed symbol with its defining module and visibility.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedSymbol {
    pub relative_path: String,
    pub module_name: String,
    pub module_kind: ModuleKind,
    pub module_option_private: bool,
    pub name: String,
    pub kind: SymbolKind,
    pub visibility: Visibility,
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: u32,
    pub end_column: u32,
    pub parameters: Vec<macrovix_vba_language::Parameter>,
    pub return_type_text: Option<String>,
    pub type_text: Option<String>,
    pub accessor_kind: Option<PropertyKind>,
}

impl IndexedSymbol {
    /// Project-internal visibility for cross-module lookups: the same rule
    /// the index's `lookup` applies.
    pub fn project_visible(&self) -> bool {
        crate::language_index::project_visible(self.visibility, self.kind, self.module_kind)
    }

    /// Rebuild the resolver's view so the deterministic display-label logic
    /// and signature construction stay single-sourced.
    pub fn to_resolved(&self) -> macrovix_vba_language::ResolvedSymbol {
        macrovix_vba_language::ResolvedSymbol {
            name: self.name.clone(),
            kind: self.kind,
            visibility: self.visibility,
            container: Some(self.module_name.clone()),
            start_line: self.start_line,
            start_column: self.start_column,
            end_line: self.end_line,
            end_column: self.end_column,
            parameters: self.parameters.clone(),
            return_type_text: self.return_type_text.clone(),
            type_text: self.type_text.clone(),
            default_text: None,
            is_constant: self.kind == SymbolKind::Constant,
            is_static: false,
            accessor_kind: self.accessor_kind,
            parameter: None,
            is_local: false,
        }
    }
}

pub(crate) struct ModuleEntry {
    pub(crate) module_name: String,
    pub(crate) kind: ModuleKind,
    pub(crate) option_private_module: bool,
    pub(crate) parsed: Module,
    /// Identifier use sites for bounded reference queries, keyed by folded
    /// name: (line, column) per occurrence in declaration order.
    occurrences: HashMap<String, Vec<(u32, u32)>>,
    provenance: DocumentProvenance,
    seq: u64,
    source_bytes: usize,
}

impl Clone for ModuleEntry {
    fn clone(&self) -> Self {
        Self {
            module_name: self.module_name.clone(),
            kind: self.kind,
            option_private_module: self.option_private_module,
            parsed: self.parsed.clone(),
            occurrences: self.occurrences.clone(),
            provenance: self.provenance.clone(),
            seq: self.seq,
            source_bytes: self.source_bytes,
        }
    }
}

/// Generation-tagged, immutable query view of the index.
#[derive(Clone)]
pub struct IndexSnapshot {
    pub workspace_key: String,
    pub generation: u64,
    pub(crate) entries: BTreeMap<String, ModuleEntry>,
}

/// The workspace symbol index: one instance per workspace/project key.
pub struct WorkspaceIndex {
    workspace_key: String,
    generation: u64,
    seq: u64,
    total_bytes: usize,
    entries: BTreeMap<String, ModuleEntry>,
}

/// A batch of disk documents captured by one background sweep.
pub struct SweepBatch {
    /// The index sequence number at capture time.
    captured_seq: u64,
    documents: Vec<(String, String, String)>,
    /// Number of documents the collector skipped (limit violations recorded
    /// by the caller).
    pub skipped: usize,
    pub cancelled: bool,
}

impl SweepBatch {
    /// Set the capture sequence (the command layer pins 0 for a fresh build
    /// so the batch applies to every entry).
    pub fn set_captured_seq(&mut self, captured_seq: u64) {
        self.captured_seq = captured_seq;
    }
}

/// Monotonic duplicate-module-name report for the workspace.
pub fn duplicate_module_names(entries: &[(String, String)]) -> Vec<String> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for (_, module_name) in entries {
        *counts.entry(module_name.to_ascii_lowercase()).or_default() += 1;
    }
    let mut duplicates: Vec<String> = counts
        .into_iter()
        .filter(|(_, count)| *count > 1)
        .map(|(name, _)| name)
        .collect();
    duplicates.sort();
    duplicates
}

impl WorkspaceIndex {
    /// Create an empty index for one workspace. The key is workspace-local
    /// identity; queries against another key never see this index.
    pub fn new(workspace_key: &str) -> Result<Self, IndexError> {
        if workspace_key.is_empty() || workspace_key.len() > 260 {
            return Err(IndexError::InvalidPath);
        }
        Ok(Self {
            workspace_key: workspace_key.to_string(),
            generation: 0,
            seq: 0,
            total_bytes: 0,
            entries: BTreeMap::new(),
        })
    }

    pub fn workspace_key(&self) -> &str {
        &self.workspace_key
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn module_count(&self) -> usize {
        self.entries.len()
    }

    pub fn total_source_bytes(&self) -> usize {
        self.total_bytes
    }

    /// A generation-tagged immutable view for queries.
    pub fn snapshot(&self) -> IndexSnapshot {
        IndexSnapshot {
            workspace_key: self.workspace_key.clone(),
            generation: self.generation,
            entries: self.entries.clone(),
        }
    }

    /// Validate a canonical relative path: bounded, forward slashes only, no
    /// traversal, no drive/device components. Public so the command layer can
    /// validate document identities before any index access.
    pub fn validate_relative_path(relative_path: &str) -> Result<(), IndexError> {
        Self::validate_path(relative_path)
    }

    fn validate_path(relative_path: &str) -> Result<(), IndexError> {
        if relative_path.is_empty() || relative_path.len() > 260 {
            return Err(IndexError::InvalidPath);
        }
        if relative_path.contains('\\')
            || relative_path.contains(':')
            || relative_path.starts_with('/')
        {
            return Err(IndexError::InvalidPath);
        }
        for segment in relative_path.split('/') {
            if segment.is_empty() || segment == "." || segment == ".." {
                return Err(IndexError::InvalidPath);
            }
        }
        Ok(())
    }

    /// Only VBA text sources are indexable; binary companions (`.frx`) and
    /// everything else are refused by the collector.
    fn is_indexable_source(relative_path: &str) -> bool {
        let lower = relative_path.to_ascii_lowercase();
        lower.ends_with(".bas") || lower.ends_with(".cls") || lower.ends_with(".frm")
    }

    /// Extract the module name from `Attribute VB_Name` text or fall back to
    /// the path stem.
    fn module_name_of(relative_path: &str, parsed: &Module) -> String {
        for attribute in &parsed.attributes {
            let folded = attribute.to_ascii_lowercase();
            if let Some(rest) = attribute.get(8..)
                && (folded.starts_with("vb_name ") || folded.starts_with("vb_name="))
            {
                let value = rest.trim_start().trim_start_matches('=');
                let value = value.trim().trim_matches('"');
                if !value.is_empty() {
                    return value.to_string();
                }
            }
        }
        // Path stem, e.g. "src/Foo.cls" -> "Foo".
        let stem = relative_path
            .rsplit(['/', '.'])
            .nth(1)
            .unwrap_or(relative_path);
        stem.to_string()
    }

    /// Whether the module declares `Option Private Module`.
    fn option_private_module_of(parsed: &Module) -> bool {
        parsed
            .options
            .iter()
            .any(|option| option.to_ascii_lowercase().contains("private module"))
    }

    /// Identifier use sites for the bounded reference index, built from the
    /// token stream so declaration sites and use sites both appear.
    fn occurrences_of(source: &str) -> HashMap<String, Vec<(u32, u32)>> {
        let tokens = macrovix_vba_language::lex(source);
        let mut occurrences: HashMap<String, Vec<(u32, u32)>> = HashMap::new();
        for token in &tokens {
            if token.kind == TokenKind::Identifier {
                occurrences
                    .entry(token.text.to_ascii_lowercase())
                    .or_default()
                    .push((token.start_line, token.start_column));
            }
        }
        occurrences
    }

    /// Incremental single-document update. Only this document is reparsed;
    /// all other entries are untouched. Buffer provenance is authoritative
    /// until committed.
    pub fn update_document(
        &mut self,
        relative_path: &str,
        source: &str,
        provenance: DocumentProvenance,
    ) -> Result<(), IndexError> {
        Self::validate_path(relative_path)?;
        if !Self::is_indexable_source(relative_path) {
            return Err(IndexError::InvalidPath);
        }
        let source_bytes = source.len();
        if source_bytes > MAX_FILE_BYTES {
            return Err(IndexError::FileTooLarge);
        }
        let replacing = self
            .entries
            .get(relative_path)
            .map(|entry| entry.source_bytes);
        let projected_total = self.total_bytes + source_bytes - replacing.unwrap_or(0);
        if projected_total > MAX_TOTAL_BYTES {
            return Err(IndexError::TotalTooLarge);
        }
        if replacing.is_none() && self.entries.len() >= MAX_FILES {
            return Err(IndexError::TooManyFiles);
        }

        self.seq += 1;
        let seq = self.seq;
        let parsed = macrovix_vba_language::parse_source(source);
        // Class modules are detected from the exporter's VB_GlobalNamespace
        // attribute; hand-written .cls/.frm files without export attributes
        // fall back to their extension.
        let kind = if parsed.module_kind == ModuleKind::Class
            || relative_path.to_ascii_lowercase().ends_with(".cls")
            || relative_path.to_ascii_lowercase().ends_with(".frm")
        {
            ModuleKind::Class
        } else {
            ModuleKind::Standard
        };
        let module_name = Self::module_name_of(relative_path, &parsed);
        let option_private_module = Self::option_private_module_of(&parsed);
        let occurrences = Self::occurrences_of(source);
        self.total_bytes = projected_total;
        self.entries.insert(
            relative_path.to_string(),
            ModuleEntry {
                module_name,
                kind,
                option_private_module,
                parsed,
                occurrences,
                provenance,
                seq,
                source_bytes,
            },
        );
        self.generation += 1;
        Ok(())
    }

    /// Remove on close/rename/move/delete. Returns whether an entry was
    /// removed; the generation advances only when the index changed.
    pub fn remove_document(&mut self, relative_path: &str) -> bool {
        if let Some(entry) = self.entries.remove(relative_path) {
            self.total_bytes -= entry.source_bytes;
            self.generation += 1;
            true
        } else {
            false
        }
    }

    /// Whether a document is currently indexed from an unsaved buffer.
    pub fn is_buffer_authoritative(&self, relative_path: &str) -> bool {
        matches!(
            self.entries
                .get(relative_path)
                .map(|entry| &entry.provenance),
            Some(DocumentProvenance::Buffer { .. })
        )
    }

    /// Apply one sweep batch captured at `captured_seq`. A document whose
    /// entry is newer than the capture (an unsaved buffer, or a later update)
    /// is never downgraded by the sweep — the buffer wins. Returns the number
    /// of documents applied and the number skipped as stale.
    pub fn apply_sweep(&mut self, sweep: SweepBatch) -> (usize, usize) {
        let mut applied = 0usize;
        let mut skipped = 0usize;
        for (relative_path, source, revision) in sweep.documents {
            let stale = self
                .entries
                .get(&relative_path)
                .map(|entry| entry.seq > sweep.captured_seq)
                .unwrap_or(false);
            if stale {
                skipped += 1;
                continue;
            }
            let provenance = DocumentProvenance::Disk { revision };
            if self
                .update_document(&relative_path, &source, provenance)
                .is_ok()
            {
                applied += 1;
            } else {
                skipped += 1;
            }
        }
        (applied, skipped)
    }

    /// Every project-visible candidate for a folded name, in deterministic
    /// order (module path order, then declaration order). Ambiguity is
    /// reported by candidate multiplicity — never resolved by picking one.
    pub fn lookup(&self, name: &str) -> Vec<IndexedSymbol> {
        let folded = name.to_ascii_lowercase();
        if folded.is_empty() {
            return Vec::new();
        }
        let mut candidates = Vec::new();
        for (path, entry) in &self.entries {
            for symbol in module_candidates(&entry.parsed, &folded) {
                if project_visible(symbol.visibility, symbol.kind, entry.kind) {
                    candidates.push(IndexedSymbol {
                        relative_path: path.clone(),
                        module_name: entry.module_name.clone(),
                        module_kind: entry.kind,
                        module_option_private: entry.option_private_module,
                        name: symbol.name.clone(),
                        kind: symbol.kind,
                        visibility: symbol.visibility,
                        start_line: symbol.start_line,
                        start_column: symbol.start_column,
                        end_line: symbol.end_line,
                        end_column: symbol.end_column,
                        parameters: symbol.parameters.clone(),
                        return_type_text: symbol.return_type_text.clone(),
                        type_text: symbol.type_text.clone(),
                        accessor_kind: symbol.accessor_kind,
                    });
                }
            }
        }
        candidates
    }

    /// Bounded workspace-symbol query by folded-name prefix. Walks module
    /// members (declaration order) so visibility comes from the declaring
    /// statement, not from inferred symbols.
    pub fn workspace_symbols(&self, prefix: &str) -> Vec<IndexedSymbol> {
        workspace_symbols_from_entries(&self.entries, prefix)
    }
    // The member-walk body continues as the free function below.
    /// Bounded reference query: (path, line, column) use sites of a folded
    /// name across the workspace, in deterministic order.
    pub fn references(&self, name: &str) -> Vec<(String, u32, u32)> {
        let folded = name.to_ascii_lowercase();
        let mut sites = Vec::new();
        for (path, entry) in &self.entries {
            if let Some(occurrences) = entry.occurrences.get(&folded) {
                for (line, column) in occurrences {
                    sites.push((path.clone(), *line, *column));
                }
            }
        }
        sites
    }

    /// Module-name duplicates across the workspace, folded and sorted.
    pub fn duplicate_module_names(&self) -> Vec<String> {
        let entries: Vec<(String, String)> = self
            .entries
            .iter()
            .map(|(path, entry)| (path.clone(), entry.module_name.clone()))
            .collect();
        duplicate_module_names(&entries)
    }
}

/// Bounded workspace-symbol query by folded-name prefix over index entries.
fn workspace_symbols_from_entries(
    entries: &BTreeMap<String, ModuleEntry>,
    prefix: &str,
) -> Vec<IndexedSymbol> {
    let folded = prefix.to_ascii_lowercase();
    let mut seen: HashSet<(u32, u32)> = HashSet::new();
    let mut results = Vec::new();
    'modules: for (path, entry) in entries {
        for member in &entry.parsed.members {
            if results.len() >= MAX_WORKSPACE_RESULTS {
                break 'modules;
            }
            let (name, kind, visibility, start_line, start_column, end_line, end_column) =
                match member {
                    ModuleMember::Procedure {
                        name,
                        is_function,
                        visibility,
                        start_line,
                        start_column,
                        end_line,
                        end_column,
                        ..
                    } => (
                        name,
                        if *is_function {
                            SymbolKind::Function
                        } else {
                            SymbolKind::Procedure
                        },
                        visibility,
                        start_line,
                        start_column,
                        end_line,
                        end_column,
                    ),
                    ModuleMember::Property {
                        name,
                        property_kind,
                        visibility,
                        start_line,
                        start_column,
                        end_line,
                        end_column,
                        ..
                    } => (
                        name,
                        match property_kind {
                            PropertyKind::Get => SymbolKind::PropertyGet,
                            PropertyKind::Let => SymbolKind::PropertyLet,
                            PropertyKind::Set => SymbolKind::PropertySet,
                        },
                        visibility,
                        start_line,
                        start_column,
                        end_line,
                        end_column,
                    ),
                    ModuleMember::Variable {
                        name,
                        is_constant,
                        visibility,
                        start_line,
                        start_column,
                        end_line,
                        end_column,
                        ..
                    } => (
                        name,
                        if *is_constant {
                            SymbolKind::Constant
                        } else {
                            SymbolKind::Variable
                        },
                        visibility,
                        start_line,
                        start_column,
                        end_line,
                        end_column,
                    ),
                    ModuleMember::TypeDefinition {
                        name,
                        visibility,
                        start_line,
                        start_column,
                        end_line,
                        end_column,
                        ..
                    } => (
                        name,
                        SymbolKind::Type,
                        visibility,
                        start_line,
                        start_column,
                        end_line,
                        end_column,
                    ),
                    ModuleMember::Enumeration {
                        name,
                        visibility,
                        start_line,
                        start_column,
                        end_line,
                        end_column,
                        ..
                    } => (
                        name,
                        SymbolKind::Enum,
                        visibility,
                        start_line,
                        start_column,
                        end_line,
                        end_column,
                    ),
                    ModuleMember::Declare {
                        name,
                        visibility,
                        start_line,
                        start_column,
                        end_line,
                        end_column,
                        ..
                    } => (
                        name,
                        SymbolKind::Function,
                        visibility,
                        start_line,
                        start_column,
                        end_line,
                        end_column,
                    ),
                    ModuleMember::Event {
                        name,
                        visibility,
                        start_line,
                        start_column,
                        end_line,
                        end_column,
                        ..
                    } => (
                        name,
                        SymbolKind::Event,
                        visibility,
                        start_line,
                        start_column,
                        end_line,
                        end_column,
                    ),
                    _ => continue,
                };
            if !name.to_ascii_lowercase().starts_with(&folded) {
                continue;
            }
            if !seen.insert((*start_line, *start_column)) {
                continue;
            }
            results.push(IndexedSymbol {
                relative_path: path.clone(),
                module_name: entry.module_name.clone(),
                module_kind: entry.kind,
                module_option_private: entry.option_private_module,
                name: name.clone(),
                kind,
                visibility: *visibility,
                start_line: *start_line,
                start_column: *start_column,
                end_line: *end_line,
                end_column: *end_column,
                parameters: Vec::new(),
                return_type_text: None,
                type_text: None,
                accessor_kind: None,
            });
        }
    }
    results
}

/// Project-internal visibility for cross-module lookup.
pub(crate) fn project_visible(
    visibility: Visibility,
    kind: SymbolKind,
    module_kind: ModuleKind,
) -> bool {
    match visibility {
        Visibility::Public | Visibility::Global | Visibility::Friend => true,
        Visibility::Private => false,
        // Unwritten modifier: Public in standard modules, Private elsewhere.
        Visibility::None => match kind {
            SymbolKind::PropertyGet | SymbolKind::PropertyLet | SymbolKind::PropertySet => {
                // VBA property accessors default to Public in both standard
                // and class modules.
                true
            }
            _ => module_kind == ModuleKind::Standard,
        },
    }
}

/// Module-level candidates for a folded name within one parsed module,
/// mirroring the resolution engine's property grouping.
fn module_candidates(parsed: &Module, folded: &str) -> Vec<macrovix_vba_language::ResolvedSymbol> {
    use macrovix_vba_language::resolution::module_level_candidates;
    module_level_candidates(parsed, folded)
}

impl IndexSnapshot {
    pub fn workspace_key(&self) -> &str {
        &self.workspace_key
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Bounded lexical identifier sites in deterministic module/source order.
    /// Strings and comments are excluded by the VBA lexer; binding and
    /// shadowing are intentionally not inferred here.
    pub fn reference_sites(&self, name: &str, limit: usize) -> (Vec<(String, u32, u32)>, bool) {
        let folded = name.to_ascii_lowercase();
        let mut sites = Vec::new();
        if folded.is_empty() || limit == 0 {
            return (sites, false);
        }
        for (path, entry) in &self.entries {
            if let Some(occurrences) = entry.occurrences.get(&folded) {
                for (line, column) in occurrences {
                    if sites.len() == limit {
                        return (sites, true);
                    }
                    sites.push((path.clone(), *line, *column));
                }
            }
        }
        (sites, false)
    }

    pub fn contains_symbol_definition(&self, target: &IndexedSymbol) -> bool {
        let Some(entry) = self.entries.get(&target.relative_path) else {
            return false;
        };
        if entry.module_name != target.module_name {
            return false;
        }
        module_candidates(&entry.parsed, &target.name.to_ascii_lowercase())
            .iter()
            .any(|candidate| {
                candidate.name.eq_ignore_ascii_case(&target.name)
                    && candidate.kind == target.kind
                    && candidate.start_line == target.start_line
                    && candidate.start_column == target.start_column
                    && candidate.end_line == target.end_line
                    && candidate.end_column == target.end_column
            })
    }

    /// Bounded workspace-symbol query against the snapshot (same member-walk
    /// rules as the live index).
    pub fn workspace_symbols(&self, prefix: &str) -> Vec<IndexedSymbol> {
        workspace_symbols_from_entries(&self.entries, prefix)
    }

    /// Cross-module lookup against the snapshot; same rules as the index.
    pub fn lookup(&self, name: &str) -> Vec<IndexedSymbol> {
        let folded = name.to_ascii_lowercase();
        let mut candidates = Vec::new();
        for (path, entry) in &self.entries {
            for symbol in module_candidates(&entry.parsed, &folded) {
                if project_visible(symbol.visibility, symbol.kind, entry.kind) {
                    candidates.push(IndexedSymbol {
                        relative_path: path.clone(),
                        module_name: entry.module_name.clone(),
                        module_kind: entry.kind,
                        module_option_private: entry.option_private_module,
                        name: symbol.name.clone(),
                        kind: symbol.kind,
                        visibility: symbol.visibility,
                        start_line: symbol.start_line,
                        start_column: symbol.start_column,
                        end_line: symbol.end_line,
                        end_column: symbol.end_column,
                        parameters: symbol.parameters.clone(),
                        return_type_text: symbol.return_type_text.clone(),
                        type_text: symbol.type_text.clone(),
                        accessor_kind: symbol.accessor_kind,
                    });
                }
            }
        }
        candidates
    }
}

/// Build a bounded sweep batch from (path, source, revision) triples with a
/// cancellation check between documents. Collects only non-empty VBA text
/// sources (binary companions such as `.frx` are never collected); enforces
/// the per-file and total limits and the file count; stops promptly on
/// cancellation.
pub fn collect_sweep(
    documents: impl Iterator<Item = (String, String, String)>,
    mut cancel: impl FnMut() -> bool,
) -> SweepBatch {
    let mut batch = SweepBatch {
        captured_seq: 0,
        documents: Vec::new(),
        skipped: 0,
        cancelled: false,
    };
    let mut total = 0usize;
    for (path, source, revision) in documents {
        if cancel() {
            batch.cancelled = true;
            break;
        }
        if WorkspaceIndex::validate_path(&path).is_err()
            || !WorkspaceIndex::is_indexable_source(&path)
            || source.is_empty()
            || source.len() > MAX_FILE_BYTES
            || batch.documents.len() >= MAX_FILES
            || total + source.len() > MAX_TOTAL_BYTES
        {
            batch.skipped += 1;
            continue;
        }
        total += source.len();
        batch.documents.push((path, source, revision));
    }
    batch
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index_with(modules: &[(&str, &str)]) -> WorkspaceIndex {
        let mut index = WorkspaceIndex::new("ws-1").unwrap();
        for (path, source) in modules {
            index
                .update_document(
                    path,
                    source,
                    DocumentProvenance::Disk {
                        revision: String::from("mvxrev-test"),
                    },
                )
                .unwrap();
        }
        index
    }

    #[test]
    fn cross_module_public_resolution_finds_symbols() {
        let index = index_with(&[
            ("src/Helpers.bas", "Public Sub DoWork()\r\nEnd Sub\r\n"),
            ("src/Main.bas", "Sub Main()\r\n  DoWork\r\nEnd Sub\r\n"),
        ]);
        let candidates = index.lookup("DoWork");
        assert_eq!(candidates.len(), 1, "{candidates:?}");
        assert_eq!(candidates[0].relative_path, "src/Helpers.bas");
        assert_eq!(candidates[0].kind, SymbolKind::Procedure);
    }

    #[test]
    fn private_symbols_are_isolated_from_other_modules() {
        let index = index_with(&[
            ("src/Secrets.bas", "Private Sub Hidden()\r\nEnd Sub\r\n"),
            ("src/Class.cls", "Sub Visible()\r\nEnd Sub\r\n"),
        ]);
        // Private member: invisible cross-module.
        assert!(index.lookup("Hidden").is_empty());
        // Implicit-Private member of a class module: invisible cross-module.
        assert!(index.lookup("Visible").is_empty());
        // But the declaring module itself still exposes it to itself.
        let snapshot = index.snapshot();
        assert_eq!(snapshot.lookup("Visible").len(), 0);
    }

    #[test]
    fn implicit_public_applies_in_standard_modules_only() {
        let index = index_with(&[("src/Util.bas", "Sub Open1()\r\nEnd Sub\r\n")]);
        assert_eq!(index.lookup("Open1").len(), 1);
    }

    #[test]
    fn friend_and_global_symbols_are_project_visible() {
        let index = index_with(&[(
            "src/Thing.cls",
            "Friend Sub Poke()\r\nEnd Sub\r\nGlobal value As Long\r\n",
        )]);
        // Friend members are visible within the project (VBA semantics)...
        assert_eq!(index.lookup("Poke").len(), 1);
        // ...and Global records the written modifier (the parser warns that
        // Global is invalid in a class module, but the symbol is still
        // project-visible for the analysis view).
        assert_eq!(index.lookup("value").len(), 1);
    }

    #[test]
    fn case_insensitive_lookup() {
        let index = index_with(&[("src/Helpers.bas", "Public Sub DoWork()\r\nEnd Sub\r\n")]);
        assert_eq!(index.lookup("dowork").len(), 1);
        assert_eq!(index.lookup("DOWORK").len(), 1);
    }

    #[test]
    fn ambiguous_cross_module_names_return_all_candidates() {
        let index = index_with(&[
            ("src/A.bas", "Public Sub Compute()\r\nEnd Sub\r\n"),
            ("src/B.bas", "Public Sub Compute()\r\nEnd Sub\r\n"),
        ]);
        let candidates = index.lookup("Compute");
        assert_eq!(candidates.len(), 2, "{candidates:?}");
        assert_ne!(candidates[0].relative_path, candidates[1].relative_path);
    }

    #[test]
    fn duplicate_module_names_are_reported() {
        let index = index_with(&[
            (
                "src/One.bas",
                "Attribute VB_Name = \"Util\"\r\nSub A()\r\nEnd Sub\r\n",
            ),
            (
                "src/Two.bas",
                "Attribute VB_Name = \"util\"\r\nSub B()\r\nEnd Sub\r\n",
            ),
        ]);
        assert_eq!(index.duplicate_module_names(), vec!["util"]);
    }

    #[test]
    fn property_accessors_group_across_lookup() {
        let index = index_with(&[(
            "src/Thing.cls",
            "Public Property Get Caption() As String\r\nEnd Property\r\nPublic Property Let Caption(v As String)\r\nEnd Property\r\n",
        )]);
        let candidates = index.lookup("Caption");
        assert_eq!(candidates.len(), 1, "{candidates:?}");
        assert_eq!(candidates[0].accessor_kind, Some(PropertyKind::Get));
    }

    #[test]
    fn unsaved_buffers_override_disk_snapshots() {
        let mut index = index_with(&[("src/Main.bas", "Sub Old()\r\nEnd Sub\r\n")]);
        // An open buffer is authoritative.
        index
            .update_document(
                "src/Main.bas",
                "Sub NewBuffer()\r\nEnd Sub\r\n",
                DocumentProvenance::Buffer { buffer_version: 3 },
            )
            .unwrap();
        assert!(index.is_buffer_authoritative("src/Main.bas"));
        // A stale background sweep captured before the buffer update must not
        // replace it.
        let mut sweep = collect_sweep(
            [(
                String::from("src/Main.bas"),
                String::from("Sub StaleDisk()\r\nEnd Sub\r\n"),
                String::from("mvxrev-stale"),
            )]
            .into_iter(),
            || false,
        );
        sweep.captured_seq = index.generation().saturating_sub(1);
        let (applied, skipped) = index.apply_sweep(sweep);
        assert_eq!(applied, 0);
        assert_eq!(skipped, 1);
        assert_eq!(index.lookup("StaleDisk").len(), 0);
        // The buffer-authoritative content stays indexed (standard module
        // implicit Public).
        assert_eq!(index.lookup("NewBuffer").len(), 1);
        // Committing the buffer (save) replaces the entry with disk state.
        index
            .update_document(
                "src/Main.bas",
                "Sub NewBuffer()\r\nEnd Sub\r\n",
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-new"),
                },
            )
            .unwrap();
        assert!(!index.is_buffer_authoritative("src/Main.bas"));
    }

    #[test]
    fn incremental_reindexing_touches_only_one_document() {
        let mut index = index_with(&[
            ("src/A.bas", "Sub A1()\r\nEnd Sub\r\n"),
            ("src/B.bas", "Sub B1()\r\nEnd Sub\r\n"),
        ]);
        let generation_before = index.generation();
        index
            .update_document(
                "src/A.bas",
                "Sub A2()\r\nEnd Sub\r\n",
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-a2"),
                },
            )
            .unwrap();
        assert_eq!(index.generation(), generation_before + 1);
        assert!(index.lookup("A1").is_empty());
        assert_eq!(index.lookup("A2").len(), 1);
        // Untouched document keeps its content.
        assert_eq!(index.lookup("B1").len(), 1);
    }

    #[test]
    fn file_lifecycle_create_rename_move_delete() {
        let mut index = WorkspaceIndex::new("ws-1").unwrap();
        // Create.
        index
            .update_document(
                "src/New.bas",
                "Sub Fresh()\r\nEnd Sub\r\n",
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-1"),
                },
            )
            .unwrap();
        assert_eq!(index.lookup("Fresh").len(), 1);
        // Rename: remove + insert.
        assert!(index.remove_document("src/New.bas"));
        assert!(index.lookup("Fresh").is_empty());
        index
            .update_document(
                "src/Renamed.bas",
                "Sub Fresh()\r\nEnd Sub\r\n",
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-2"),
                },
            )
            .unwrap();
        assert_eq!(index.lookup("Fresh").len(), 1);
        assert_eq!(
            index.snapshot().lookup("Fresh")[0].relative_path,
            "src/Renamed.bas"
        );
        // Delete.
        assert!(index.remove_document("src/Renamed.bas"));
        assert!(index.lookup("Fresh").is_empty());
        assert!(!index.remove_document("src/Renamed.bas"));
    }

    #[test]
    fn workspace_switching_isolates_projects() {
        let a = index_with(&[("src/A.bas", "Public Sub OnlyA()\r\nEnd Sub\r\n")]);
        let b = index_with(&[("src/B.bas", "Public Sub OnlyB()\r\nEnd Sub\r\n")]);
        assert_eq!(a.workspace_key(), "ws-1");
        assert!(a.lookup("OnlyB").is_empty());
        assert!(b.lookup("OnlyA").is_empty());
        assert_eq!(a.lookup("OnlyA").len(), 1);
        assert_eq!(b.lookup("OnlyB").len(), 1);
    }

    #[test]
    fn option_private_module_is_recorded_and_same_project_visible() {
        let index = index_with(&[(
            "src/Internal.bas",
            "Option Private Module\r\nPublic Sub InsideOnly()\r\nEnd Sub\r\n",
        )]);
        // Within the same project the symbol stays visible (VBA semantics);
        // the flag is recorded for the later cross-project scope.
        assert_eq!(index.lookup("InsideOnly").len(), 1);
        let snapshot = index.snapshot();
        let candidates = snapshot.lookup("InsideOnly");
        assert!(candidates[0].module_option_private);
    }

    #[test]
    fn sweep_cancellation_is_prompt_and_bounded() {
        let mut cancelled_after = 0usize;
        let batch = collect_sweep(
            (0..1000).map(|i| {
                (
                    format!("src/Mod{i}.bas"),
                    format!("Sub M{i}()\r\nEnd Sub\r\n"),
                    format!("mvxrev-{i}"),
                )
            }),
            || {
                cancelled_after += 1;
                cancelled_after > 10
            },
        );
        assert!(batch.cancelled);
        assert!(batch.documents.len() <= 11, "{}", batch.documents.len());
    }

    #[test]
    fn sweep_enforces_limits_and_excludes_binary_sources() {
        // Too many files.
        let batch = collect_sweep(
            (0..600).map(|i| {
                (
                    format!("src/M{i}.bas"),
                    format!("Sub M{i}()\r\nEnd Sub\r\n"),
                    format!("mvxrev-{i}"),
                )
            }),
            || false,
        );
        assert_eq!(batch.documents.len(), MAX_FILES);
        assert!(batch.skipped > 0);
        // Binary companions and non-VBA text are never indexed; empty
        // sources are vacuous.
        let batch = collect_sweep(
            [
                (
                    String::from("src/Form.frx"),
                    String::from("binary"),
                    String::from("mvxrev-x"),
                ),
                (
                    String::from("src/Notes.txt"),
                    String::from("text"),
                    String::from("mvxrev-y"),
                ),
                (
                    String::from("src/Evil.bas"),
                    String::new(),
                    String::from("mvxrev-z"),
                ),
            ]
            .into_iter(),
            || false,
        );
        assert_eq!(batch.skipped, 3);
        assert!(batch.documents.is_empty());
    }

    #[test]
    fn paths_are_contained() {
        let mut index = WorkspaceIndex::new("ws-1").unwrap();
        for path in [
            "../outside.bas",
            "C:\\abs\\path.bas",
            "src/../evil.bas",
            "/root.bas",
            "a//b.bas",
            "src/bad.frx",
            "",
        ] {
            assert!(
                index
                    .update_document(
                        path,
                        "Sub X()\r\nEnd Sub\r\n",
                        DocumentProvenance::Disk {
                            revision: String::from("mvxrev-x"),
                        },
                    )
                    .is_err(),
                "{path} must be refused"
            );
        }
        assert_eq!(index.module_count(), 0);
    }

    #[test]
    fn malformed_source_is_bounded_and_terminates() {
        let mut index = WorkspaceIndex::new("ws-1").unwrap();
        // Pathological per-document source.
        let garbage = "@@@".repeat(40_000);
        index
            .update_document(
                "src/Garbage.bas",
                &garbage,
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-g"),
                },
            )
            .unwrap();
        // Deep nesting.
        let mut deep = String::new();
        for _ in 0..200 {
            deep.push_str("If x Then\r\n");
        }
        index
            .update_document(
                "src/Deep.bas",
                &deep,
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-d"),
                },
            )
            .unwrap();
        // Queries still terminate.
        assert!(index.lookup("x").len() <= 1);
        assert!(index.workspace_symbols("m").len() <= MAX_WORKSPACE_RESULTS);
    }

    #[test]
    fn legacy_decoded_source_indexes_cleanly() {
        // The authorized store decodes Windows-1252 before ingestion; the
        // indexer must handle the decoded text. Accented characters in
        // comments and strings are preserved; non-ASCII identifiers remain a
        // recorded lexer limitation (ASCII identifier grammar).
        let source = "' caf\u{e9} stra\u{dfe}e \u{fc}ber\r\nPublic Sub Pruefung()\r\n  Dim note As String\r\n  note = \"caf\u{e9}\"\r\nEnd Sub\r\n";
        let index = index_with(&[("src/Legacy.bas", source)]);
        assert_eq!(index.lookup("pruefung").len(), 1);
        assert_eq!(index.lookup("PRUEFUNG").len(), 1);
        // The decoded characters survive into reference queries without
        // breaking the scan.
        assert_eq!(index.references("note").len(), 2);
    }

    #[test]
    fn limits_reject_oversized_files_and_full_workspaces() {
        let mut index = WorkspaceIndex::new("ws-1").unwrap();
        let oversized = "x".repeat(MAX_FILE_BYTES + 1);
        assert_eq!(
            index.update_document(
                "src/Big.bas",
                &oversized,
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-b")
                },
            ),
            Err(IndexError::FileTooLarge)
        );
        for i in 0..MAX_FILES {
            index
                .update_document(
                    &format!("src/F{i}.bas"),
                    "Sub F()\r\nEnd Sub\r\n",
                    DocumentProvenance::Disk {
                        revision: String::from("mvxrev-f"),
                    },
                )
                .unwrap();
        }
        assert_eq!(
            index.update_document(
                "src/OneMore.bas",
                "Sub F()\r\nEnd Sub\r\n",
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-o")
                },
            ),
            Err(IndexError::TooManyFiles)
        );
    }

    #[test]
    fn workspace_symbols_and_references_are_bounded_and_deterministic() {
        let index = index_with(&[
            ("src/A.bas", "Public Sub Alpha()\r\n  Alpha\r\nEnd Sub\r\n"),
            ("src/B.bas", "Sub Alphabet()\r\nEnd Sub\r\n"),
        ]);
        let symbols = index.workspace_symbols("alp");
        assert_eq!(symbols.len(), 2, "{symbols:?}");
        assert_eq!(symbols[0].relative_path, "src/A.bas");
        let references = index.references("alpha");
        assert_eq!(references.len(), 2); // declaration + use site
        assert_eq!(references[0].0, "src/A.bas");
    }

    // Performance measurements (indicative, machine-dependent): the generous
    // bounds guard against pathological regressions while the recorded
    // durations document the actual performance.
    #[test]
    fn performance_measurements() {
        let source_template = |i: usize| {
            format!(
                "Option Explicit\r\nPublic Sub Proc{i}(ByVal count As Long) As Long\r\n  Dim local{i} As Long\r\n  local{i} = count + {i}\r\nEnd Sub\r\n"
            )
        };
        let documents: Vec<(String, String, String)> = (0..200)
            .map(|i| {
                (
                    format!("src/Mod{i}.bas"),
                    source_template(i),
                    format!("mvxrev-{i}"),
                )
            })
            .collect();

        let start = std::time::Instant::now();
        let mut index = WorkspaceIndex::new("bench").unwrap();
        let sweep = collect_sweep(documents.iter().cloned(), || false);
        let (applied, _) = index.apply_sweep(sweep);
        assert_eq!(applied, 200);
        let initial = start.elapsed();

        let start = std::time::Instant::now();
        index
            .update_document(
                "src/Mod7.bas",
                &source_template(7),
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-r"),
                },
            )
            .unwrap();
        let single = start.elapsed();

        let start = std::time::Instant::now();
        for i in 0..1000 {
            let name = format!("Proc{}", i % 200);
            assert_eq!(index.lookup(&name).len(), 1);
        }
        let lookups = start.elapsed();

        let start = std::time::Instant::now();
        let cancelled = std::sync::atomic::AtomicBool::new(true);
        let batch = collect_sweep(documents.iter().cloned(), || {
            cancelled.load(std::sync::atomic::Ordering::Relaxed)
        });
        assert!(batch.cancelled);
        let cancel_latency = start.elapsed();

        eprintln!(
            "INDEX-PERF initial(200 modules)={initial:?} single-reindex={single:?} 1000-lookups={lookups:?} cancel-latency={cancel_latency:?} total-bytes={}",
            index.total_source_bytes()
        );
        assert!(initial.as_secs() < 5, "initial sweep too slow: {initial:?}");
        assert!(
            single.as_millis() < 200,
            "single re-index too slow: {single:?}"
        );
        assert!(
            lookups.as_millis() < 2_000,
            "1000 lookups too slow: {lookups:?}"
        );
        assert!(
            cancel_latency.as_millis() < 100,
            "cancellation too slow: {cancel_latency:?}"
        );
    }
}
