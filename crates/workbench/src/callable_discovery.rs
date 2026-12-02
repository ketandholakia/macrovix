//! Source-first static VBA callable discovery (`NQ-04` offline portion, `ADR-041`).
//!
//! Reuses `WorkspaceIndex` / `IndexSnapshot` and `macrovix-vba-language` parsed
//! `Module` ASTs without duplicating the VBA parser. Discovered declarations
//! are strictly distinguished from verified native executable entry points and
//! NEVER authorize native macro execution.

use crate::language_index::{IndexSnapshot, WorkspaceIndex, project_visible};
use macrovix_vba_language::{
    DiagnosticSeverity, ModuleKind, ModuleMember, Parameter, PropertyKind, SymbolKind, Visibility,
    parameter_label,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CallableKind {
    Sub,
    Function,
    PropertyGet,
    PropertyLet,
    PropertySet,
    Event,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CallableExecutionStatus {
    /// Discovered purely from workspace-owned source text. Never implies native
    /// GMS identity, VBE verification, or execution authorization.
    DiscoveredSourceOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiscoveryIssueKind {
    MalformedDeclaration,
    UnsupportedDeclaration,
    TruncatedModule,
    DuplicateModuleName,
    AmbiguousCallableName,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveryIssue {
    pub relative_path: String,
    pub module_name: String,
    pub kind: DiscoveryIssueKind,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredCallable {
    pub workspace_key: String,
    pub generation: u64,
    pub relative_path: String,
    pub module_name: String,
    pub module_kind: ModuleKind,
    pub module_option_private: bool,
    pub name: String,
    pub qualified_name: String,
    pub kind: CallableKind,
    pub visibility: Visibility,
    pub is_project_visible: bool,
    pub is_entry_point_candidate: bool,
    pub is_event_handler: bool,
    pub parameters: Vec<Parameter>,
    pub return_type_text: Option<String>,
    pub signature_label: String,
    pub status: CallableExecutionStatus,
    pub ambiguous_name: bool,
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: u32,
    pub end_column: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallableDiscoveryReport {
    pub workspace_key: String,
    pub generation: u64,
    pub callables: Vec<DiscoveredCallable>,
    pub issues: Vec<DiscoveryIssue>,
    /// Always `false`: static callable discovery never authorizes native execution.
    pub authorizes_native_execution: bool,
}

/// Discover static callables from an existing `WorkspaceIndex`.
pub fn discover_callables_from_index(index: &WorkspaceIndex) -> CallableDiscoveryReport {
    discover_callables(&index.snapshot())
}

/// Discover static callables from a generation-tagged `IndexSnapshot`.
pub fn discover_callables(snapshot: &IndexSnapshot) -> CallableDiscoveryReport {
    let mut callables = Vec::new();
    let mut issues = Vec::new();

    let mut module_name_counts: HashMap<String, usize> = HashMap::new();
    for entry in snapshot.entries.values() {
        *module_name_counts
            .entry(entry.module_name.to_ascii_lowercase())
            .or_default() += 1;
    }

    for (path, entry) in &snapshot.entries {
        if module_name_counts
            .get(&entry.module_name.to_ascii_lowercase())
            .copied()
            .unwrap_or(0)
            > 1
        {
            issues.push(DiscoveryIssue {
                relative_path: path.clone(),
                module_name: entry.module_name.clone(),
                kind: DiscoveryIssueKind::DuplicateModuleName,
                severity: DiagnosticSeverity::Warning,
                message: format!("Duplicate module name '{}'.", entry.module_name),
                line: 1,
                column: 1,
            });
        }

        if entry.parsed.truncated {
            issues.push(DiscoveryIssue {
                relative_path: path.clone(),
                module_name: entry.module_name.clone(),
                kind: DiscoveryIssueKind::TruncatedModule,
                severity: DiagnosticSeverity::Warning,
                message: "Module parsing was truncated at parser bounds.".to_string(),
                line: 1,
                column: 1,
            });
        }

        for diag in &entry.parsed.diagnostics {
            issues.push(DiscoveryIssue {
                relative_path: path.clone(),
                module_name: entry.module_name.clone(),
                kind: DiscoveryIssueKind::MalformedDeclaration,
                severity: diag.severity,
                message: diag.message.clone(),
                line: diag.start_line,
                column: diag.start_column,
            });
        }

        for member in &entry.parsed.members {
            match member {
                ModuleMember::Procedure {
                    name,
                    is_function,
                    visibility,
                    parameters,
                    return_type_text,
                    start_line,
                    start_column,
                    end_line,
                    end_column,
                    ..
                } => {
                    let symbol_kind = if *is_function {
                        SymbolKind::Function
                    } else {
                        SymbolKind::Procedure
                    };
                    let kind = if *is_function {
                        CallableKind::Function
                    } else {
                        CallableKind::Sub
                    };
                    let vis_ok = project_visible(*visibility, symbol_kind, entry.kind);
                    let is_event_handler = is_event_handler_name(name, entry.kind);
                    let has_param_array = parameters.iter().any(|p| p.is_param_array);
                    let is_entry_point_candidate = entry.kind == ModuleKind::Standard
                        && vis_ok
                        && !has_param_array
                        && !is_event_handler;
                    let signature_label = format_callable_signature(
                        kind,
                        name,
                        parameters,
                        return_type_text.as_deref(),
                    );

                    callables.push(DiscoveredCallable {
                        workspace_key: snapshot.workspace_key.clone(),
                        generation: snapshot.generation,
                        relative_path: path.clone(),
                        module_name: entry.module_name.clone(),
                        module_kind: entry.kind,
                        module_option_private: entry.option_private_module,
                        name: name.clone(),
                        qualified_name: format!("{}.{}", entry.module_name, name),
                        kind,
                        visibility: *visibility,
                        is_project_visible: vis_ok,
                        is_entry_point_candidate,
                        is_event_handler,
                        parameters: parameters.clone(),
                        return_type_text: return_type_text.clone(),
                        signature_label,
                        status: CallableExecutionStatus::DiscoveredSourceOnly,
                        ambiguous_name: false,
                        start_line: *start_line,
                        start_column: *start_column,
                        end_line: *end_line,
                        end_column: *end_column,
                    });
                }
                ModuleMember::Property {
                    name,
                    property_kind,
                    visibility,
                    parameters,
                    return_type_text,
                    start_line,
                    start_column,
                    end_line,
                    end_column,
                } => {
                    let (symbol_kind, kind) = match property_kind {
                        PropertyKind::Get => (SymbolKind::PropertyGet, CallableKind::PropertyGet),
                        PropertyKind::Let => (SymbolKind::PropertyLet, CallableKind::PropertyLet),
                        PropertyKind::Set => (SymbolKind::PropertySet, CallableKind::PropertySet),
                    };
                    let vis_ok = project_visible(*visibility, symbol_kind, entry.kind);
                    let signature_label = format_callable_signature(
                        kind,
                        name,
                        parameters,
                        return_type_text.as_deref(),
                    );

                    callables.push(DiscoveredCallable {
                        workspace_key: snapshot.workspace_key.clone(),
                        generation: snapshot.generation,
                        relative_path: path.clone(),
                        module_name: entry.module_name.clone(),
                        module_kind: entry.kind,
                        module_option_private: entry.option_private_module,
                        name: name.clone(),
                        qualified_name: format!("{}.{}", entry.module_name, name),
                        kind,
                        visibility: *visibility,
                        is_project_visible: vis_ok,
                        is_entry_point_candidate: false,
                        is_event_handler: false,
                        parameters: parameters.clone(),
                        return_type_text: return_type_text.clone(),
                        signature_label,
                        status: CallableExecutionStatus::DiscoveredSourceOnly,
                        ambiguous_name: false,
                        start_line: *start_line,
                        start_column: *start_column,
                        end_line: *end_line,
                        end_column: *end_column,
                    });
                }
                ModuleMember::Event {
                    name,
                    visibility,
                    signature_text,
                    start_line,
                    start_column,
                    end_line,
                    end_column,
                } => {
                    callables.push(DiscoveredCallable {
                        workspace_key: snapshot.workspace_key.clone(),
                        generation: snapshot.generation,
                        relative_path: path.clone(),
                        module_name: entry.module_name.clone(),
                        module_kind: entry.kind,
                        module_option_private: entry.option_private_module,
                        name: name.clone(),
                        qualified_name: format!("{}.{}", entry.module_name, name),
                        kind: CallableKind::Event,
                        visibility: *visibility,
                        is_project_visible: false,
                        is_entry_point_candidate: false,
                        is_event_handler: true,
                        parameters: Vec::new(),
                        return_type_text: None,
                        signature_label: signature_text.clone(),
                        status: CallableExecutionStatus::DiscoveredSourceOnly,
                        ambiguous_name: false,
                        start_line: *start_line,
                        start_column: *start_column,
                        end_line: *end_line,
                        end_column: *end_column,
                    });
                }
                ModuleMember::Unsupported { text } => {
                    issues.push(DiscoveryIssue {
                        relative_path: path.clone(),
                        module_name: entry.module_name.clone(),
                        kind: DiscoveryIssueKind::UnsupportedDeclaration,
                        severity: DiagnosticSeverity::Warning,
                        message: format!("Unsupported declaration: {text}"),
                        line: 1,
                        column: 1,
                    });
                }
                _ => {}
            }
        }
    }

    // Mark project-visible callables with duplicate folded names as ambiguous.
    let mut visible_name_counts: HashMap<String, usize> = HashMap::new();
    for c in &callables {
        if c.is_project_visible && c.kind != CallableKind::Event {
            *visible_name_counts
                .entry(c.name.to_ascii_lowercase())
                .or_default() += 1;
        }
    }
    for c in &mut callables {
        if c.is_project_visible
            && c.kind != CallableKind::Event
            && visible_name_counts
                .get(&c.name.to_ascii_lowercase())
                .copied()
                .unwrap_or(0)
                > 1
        {
            c.ambiguous_name = true;
            issues.push(DiscoveryIssue {
                relative_path: c.relative_path.clone(),
                module_name: c.module_name.clone(),
                kind: DiscoveryIssueKind::AmbiguousCallableName,
                severity: DiagnosticSeverity::Warning,
                message: format!(
                    "Ambiguous project-visible callable name '{}' ({}).",
                    c.name, c.qualified_name
                ),
                line: c.start_line,
                column: c.start_column,
            });
        }
    }

    CallableDiscoveryReport {
        workspace_key: snapshot.workspace_key.clone(),
        generation: snapshot.generation,
        callables,
        issues,
        authorizes_native_execution: false,
    }
}

fn is_event_handler_name(name: &str, module_kind: ModuleKind) -> bool {
    module_kind == ModuleKind::Class && name.contains('_')
}

fn format_callable_signature(
    kind: CallableKind,
    name: &str,
    parameters: &[Parameter],
    return_type_text: Option<&str>,
) -> String {
    let prefix = match kind {
        CallableKind::Sub => "Sub",
        CallableKind::Function => "Function",
        CallableKind::PropertyGet => "Property Get",
        CallableKind::PropertyLet => "Property Let",
        CallableKind::PropertySet => "Property Set",
        CallableKind::Event => "Event",
    };
    let params = parameters
        .iter()
        .map(parameter_label)
        .collect::<Vec<_>>()
        .join(", ");
    match return_type_text {
        Some(ret) if !ret.is_empty() => format!("{prefix} {name}({params}) As {ret}"),
        _ => format!("{prefix} {name}({params})"),
    }
}
