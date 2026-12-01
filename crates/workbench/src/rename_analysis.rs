//! Report-only rename impact analysis (T3-10).
//!
//! This service never edits source. It reports lexical identifier candidates
//! from an immutable, generation-tagged workspace snapshot. The lexer excludes
//! comments and string literals, but this index does not prove symbol binding:
//! shadowed, unresolved, or same-name identifiers remain explicitly marked as
//! candidates for operator review.

use crate::language_index::{IndexSnapshot, IndexedSymbol};

/// Maximum lexical candidate sites returned by one report.
pub const MAX_RENAME_IMPACT_SITES: usize = 1000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameImpactSite {
    pub relative_path: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameImpactReport {
    pub workspace_key: String,
    pub index_generation: u64,
    pub symbol_name: String,
    pub declaration_path: String,
    pub declaration_line: u32,
    pub declaration_column: u32,
    /// Lexical identifier matches, not asserted semantic references.
    pub candidate_sites: Vec<RenameImpactSite>,
    pub truncated: bool,
    pub analysis_note: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameImpactError {
    EmptyName,
    StaleSnapshot,
    DeclarationNotInSnapshot,
}

impl RenameImpactError {
    pub fn as_str(self) -> &'static str {
        match self {
            RenameImpactError::EmptyName => "the selected symbol name is empty",
            RenameImpactError::StaleSnapshot => {
                "the workspace index changed; refresh rename analysis"
            }
            RenameImpactError::DeclarationNotInSnapshot => {
                "the selected declaration is not present in the workspace snapshot"
            }
        }
    }
}

/// Produce a bounded report from a pinned immutable snapshot.
///
/// `expected_generation` must be the generation used to obtain `target`.
/// Candidate sites are intentionally lexical only: callers must not turn this
/// report into edits or claim that every candidate resolves to `target`.
pub fn analyze_rename_impact(
    snapshot: &IndexSnapshot,
    expected_generation: u64,
    target: &IndexedSymbol,
) -> Result<RenameImpactReport, RenameImpactError> {
    if target.name.is_empty() {
        return Err(RenameImpactError::EmptyName);
    }
    if snapshot.generation() != expected_generation {
        return Err(RenameImpactError::StaleSnapshot);
    }
    if !snapshot.contains_symbol_definition(target) {
        return Err(RenameImpactError::DeclarationNotInSnapshot);
    }

    let (sites, index_truncated) =
        snapshot.reference_sites(&target.name, MAX_RENAME_IMPACT_SITES + 2);
    let mut candidate_sites = Vec::with_capacity(MAX_RENAME_IMPACT_SITES);
    let mut truncated = index_truncated;
    for (relative_path, line, column) in sites {
        if relative_path == target.relative_path
            && line == target.start_line
            && column == target.start_column
        {
            continue;
        }
        if candidate_sites.len() == MAX_RENAME_IMPACT_SITES {
            truncated = true;
            break;
        }
        candidate_sites.push(RenameImpactSite {
            relative_path,
            line,
            column,
        });
    }

    Ok(RenameImpactReport {
        workspace_key: snapshot.workspace_key().to_string(),
        index_generation: snapshot.generation(),
        symbol_name: target.name.clone(),
        declaration_path: target.relative_path.clone(),
        declaration_line: target.start_line,
        declaration_column: target.start_column,
        candidate_sites,
        truncated,
        analysis_note: "Lexical matches only; binding, shadowing, and unresolved names require review. No edits were made.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language_index::{DocumentProvenance, WorkspaceIndex};

    fn snapshot() -> (IndexSnapshot, IndexedSymbol) {
        let mut index = WorkspaceIndex::new("project-a").unwrap();
        index
            .update_document(
                "src/Main.bas",
                "Public Sub Alpha()\n  Alpha\n  Debug.Print \"Alpha\"\n  ' Alpha\nEnd Sub\n",
                DocumentProvenance::Buffer { buffer_version: 1 },
            )
            .unwrap();
        index
            .update_document(
                "src/Other.bas",
                "Public Sub Beta()\n  Alpha\nEnd Sub\n",
                DocumentProvenance::Buffer { buffer_version: 1 },
            )
            .unwrap();
        let snapshot = index.snapshot();
        let target = snapshot
            .lookup("Alpha")
            .into_iter()
            .find(|symbol| symbol.relative_path == "src/Main.bas")
            .unwrap();
        (snapshot, target)
    }

    #[test]
    fn reports_lexical_candidates_without_comments_strings_or_edits() {
        let (snapshot, target) = snapshot();
        let report = analyze_rename_impact(&snapshot, snapshot.generation(), &target).unwrap();
        assert_eq!(report.workspace_key, "project-a");
        assert_eq!(report.symbol_name, "Alpha");
        assert_eq!(report.candidate_sites.len(), 2);
        assert!(
            report
                .candidate_sites
                .iter()
                .any(|site| { site.relative_path == "src/Main.bas" && site.line == 2 })
        );
        assert!(
            report
                .candidate_sites
                .iter()
                .any(|site| { site.relative_path == "src/Other.bas" && site.line == 2 })
        );
        assert!(!report.analysis_note.is_empty());
        assert!(!report.truncated);
    }

    #[test]
    fn refuses_stale_generation_and_missing_declaration() {
        let (snapshot, target) = snapshot();
        assert_eq!(
            analyze_rename_impact(&snapshot, snapshot.generation() + 1, &target),
            Err(RenameImpactError::StaleSnapshot)
        );
        let mut stale_target = target;
        stale_target.start_line += 100;
        assert_eq!(
            analyze_rename_impact(&snapshot, snapshot.generation(), &stale_target),
            Err(RenameImpactError::DeclarationNotInSnapshot)
        );
    }

    #[test]
    fn caps_candidate_sites_and_marks_the_report_truncated() {
        let mut index = WorkspaceIndex::new("bounded-project").unwrap();
        let mut source = String::from("Public Sub Alpha()\n");
        for _ in 0..(MAX_RENAME_IMPACT_SITES + 5) {
            source.push_str("  Alpha\n");
        }
        source.push_str("End Sub\n");
        index
            .update_document(
                "src/Main.bas",
                &source,
                DocumentProvenance::Buffer { buffer_version: 1 },
            )
            .unwrap();

        let snapshot = index.snapshot();
        let target = snapshot.lookup("Alpha").remove(0);
        let report = analyze_rename_impact(&snapshot, snapshot.generation(), &target).unwrap();

        assert_eq!(report.candidate_sites.len(), MAX_RENAME_IMPACT_SITES);
        assert!(report.truncated);
    }

    #[test]
    fn refuses_an_empty_symbol_name() {
        let (snapshot, mut target) = snapshot();
        target.name.clear();
        assert_eq!(
            analyze_rename_impact(&snapshot, snapshot.generation(), &target),
            Err(RenameImpactError::EmptyName)
        );
    }
}
