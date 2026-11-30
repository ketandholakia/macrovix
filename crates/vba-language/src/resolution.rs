//! Deterministic, case-insensitive, scope-aware VBA name resolution.
//!
//! Scope order at a position: enclosing-procedure locals, then parameters,
//! then module-level declarations. A local shadows a module-level name; a
//! duplicate local (already warned by the parser) resolves as ambiguous —
//! ambiguity is reported with every candidate in deterministic declaration
//! order, never resolved by silently picking the first match. Property
//! Get/Let/Set accessors sharing a name are one property symbol, not
//! duplicates; the accessor group resolves to the `Get` accessor when present
//! (then `Let`, then `Set`), which is the documented deterministic choice.
//!
//! Project-level symbols are a later task (the workspace indexer); this module
//! resolves within one parsed module document.

use crate::parser::{
    Module, ModuleMember, Parameter, PropertyKind, Symbol, SymbolKind, Visibility,
};
use std::collections::HashMap;

/// A resolved symbol with the information hover, completion and signature
/// help need.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedSymbol {
    pub name: String,
    pub kind: SymbolKind,
    pub visibility: Visibility,
    pub container: Option<String>,
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: u32,
    pub end_column: u32,
    pub parameters: Vec<Parameter>,
    pub return_type_text: Option<String>,
    pub type_text: Option<String>,
    pub default_text: Option<String>,
    pub is_constant: bool,
    pub is_static: bool,
    pub accessor_kind: Option<PropertyKind>,
    /// The matching `Parameter` when this symbol is a procedure parameter.
    pub parameter: Option<Parameter>,
    /// True when resolved in a procedure-local scope (local declaration or
    /// parameter).
    pub is_local: bool,
}

/// The result of resolving one name at one position.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum Resolution {
    Resolved(ResolvedSymbol),
    /// Every candidate in declaration order; the caller must not pick one
    /// silently.
    Ambiguous(Vec<ResolvedSymbol>),
    Unresolved,
}

/// Scope-ordered, shadow-aware completion candidates at `line`: enclosing
/// procedure locals first, then parameters, then module-level declarations.
/// Names are deduplicated by folded spelling; a local shadows module-level
/// entries of the same name (the local appears, the shadowed module entry
/// does not). Ambiguous module-level names produce every candidate in
/// declaration order.
pub fn visible_names(module: &Module, line: u32) -> Vec<ResolvedSymbol> {
    let mut out: Vec<ResolvedSymbol> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Some((member, span)) = enclosing_procedure(module, line) {
        let container = member_name(member);
        for symbol in &module.symbols {
            if is_local_of(symbol, span, line) && seen.insert(symbol.name.to_ascii_lowercase()) {
                out.push(local_symbol(symbol, container.clone()));
            }
        }
        for symbol in &module.symbols {
            if is_parameter_of(symbol, span) && seen.insert(symbol.name.to_ascii_lowercase()) {
                out.push(parameter_symbol(symbol, container.clone(), member));
            }
        }
    }
    // Module-level names in declaration order; property accessor groups and
    // duplicates keep the resolve_at candidate semantics.
    let mut announced: std::collections::HashSet<String> = std::collections::HashSet::new();
    for member in &module.members {
        let name = match member {
            ModuleMember::Procedure { name, .. }
            | ModuleMember::Property { name, .. }
            | ModuleMember::Variable { name, .. }
            | ModuleMember::TypeDefinition { name, .. }
            | ModuleMember::Enumeration { name, .. }
            | ModuleMember::Declare { name, .. }
            | ModuleMember::Event { name, .. } => name,
            _ => continue,
        };
        let folded = name.to_ascii_lowercase();
        if !announced.insert(folded.clone()) {
            continue;
        }
        // A local already announced shadows same-named module declarations.
        if seen.contains(&folded) {
            continue;
        }
        for candidate in module_level_candidates(module, &folded) {
            out.push(candidate);
        }
    }
    out
}

/// Resolve `name` at `line` within one parsed module.
pub fn resolve_at(module: &Module, line: u32, name: &str) -> Resolution {
    let folded = name.to_ascii_lowercase();
    if folded.is_empty() {
        return Resolution::Unresolved;
    }
    let enclosing = enclosing_procedure(module, line);

    // 1. Locals of the enclosing procedure (they shadow module-level names).
    if let Some((member, span)) = &enclosing {
        let mut locals: Vec<ResolvedSymbol> = module
            .symbols
            .iter()
            .filter(|symbol| is_local_of(symbol, *span, line))
            .filter(|symbol| symbol.name.to_ascii_lowercase() == folded)
            .map(|symbol| local_symbol(symbol, member_name(member)))
            .collect();
        if locals.len() == 1 {
            return Resolution::Resolved(locals.remove(0));
        }
        if locals.len() > 1 {
            // Duplicate local declarations: the parser already warned.
            return Resolution::Ambiguous(locals);
        }

        // 2. Parameters of the enclosing procedure.
        let mut parameters: Vec<ResolvedSymbol> = module
            .symbols
            .iter()
            .filter(|symbol| is_parameter_of(symbol, *span))
            .filter(|symbol| symbol.name.to_ascii_lowercase() == folded)
            .map(|symbol| parameter_symbol(symbol, member_name(member), member))
            .collect();
        if parameters.len() == 1 {
            return Resolution::Resolved(parameters.remove(0));
        }
        if parameters.len() > 1 {
            return Resolution::Ambiguous(parameters);
        }
    }

    // 3. Module-level declarations (declaration order).
    let candidates = module_level_candidates(module, &folded);
    match candidates.len() {
        0 => Resolution::Unresolved,
        1 => Resolution::Resolved(candidates.into_iter().next().unwrap()),
        _ => Resolution::Ambiguous(candidates),
    }
}

/// The innermost (largest `start_line`) procedure or property whose span
/// contains `line`.
fn enclosing_procedure(module: &Module, line: u32) -> Option<(&ModuleMember, (u32, u32))> {
    module
        .members
        .iter()
        .filter_map(|member| match member {
            ModuleMember::Procedure {
                start_line,
                end_line,
                ..
            }
            | ModuleMember::Property {
                start_line,
                end_line,
                ..
            } => {
                if *start_line <= line && line <= *end_line {
                    Some((member, (*start_line, *end_line)))
                } else {
                    None
                }
            }
            _ => None,
        })
        .max_by_key(|(_, (start_line, _))| *start_line)
}

fn member_name(member: &ModuleMember) -> String {
    match member {
        ModuleMember::Procedure { name, .. }
        | ModuleMember::Property { name, .. }
        | ModuleMember::Variable { name, .. }
        | ModuleMember::TypeDefinition { name, .. }
        | ModuleMember::Enumeration { name, .. }
        | ModuleMember::Declare { name, .. }
        | ModuleMember::Event { name, .. } => name.clone(),
        _ => String::from("(unknown)"),
    }
}

/// A local variable/constant of the enclosing procedure whose span lies inside
/// the procedure body.
fn is_local_of(symbol: &Symbol, span: (u32, u32), _line: u32) -> bool {
    matches!(symbol.kind, SymbolKind::Variable | SymbolKind::Constant)
        && symbol.container.is_some()
        && symbol.start_line >= span.0
        && symbol.start_line <= span.1
}

/// A parameter symbol of the enclosing procedure (its span is inside the
/// procedure's span).
fn is_parameter_of(symbol: &Symbol, span: (u32, u32)) -> bool {
    symbol.kind == SymbolKind::Parameter
        && symbol.start_line >= span.0
        && symbol.start_line <= span.1
}

fn local_symbol(symbol: &Symbol, container: String) -> ResolvedSymbol {
    ResolvedSymbol {
        name: symbol.name.clone(),
        kind: symbol.kind,
        visibility: Visibility::None,
        container: Some(container),
        start_line: symbol.start_line,
        start_column: symbol.start_column,
        end_line: symbol.end_line,
        end_column: symbol.end_column,
        parameters: Vec::new(),
        return_type_text: None,
        type_text: symbol.type_text.clone(),
        default_text: None,
        is_constant: symbol.kind == SymbolKind::Constant,
        is_static: false,
        accessor_kind: None,
        parameter: None,
        is_local: true,
    }
}

fn parameter_symbol(symbol: &Symbol, container: String, member: &ModuleMember) -> ResolvedSymbol {
    let parameters = member_parameters(member);
    ResolvedSymbol {
        name: symbol.name.clone(),
        kind: SymbolKind::Parameter,
        visibility: Visibility::None,
        container: Some(container),
        start_line: symbol.start_line,
        start_column: symbol.start_column,
        end_line: symbol.end_line,
        end_column: symbol.end_column,
        parameters: Vec::new(),
        return_type_text: None,
        type_text: symbol.type_text.clone(),
        default_text: None,
        is_constant: false,
        is_static: false,
        accessor_kind: None,
        parameter: parameters
            .into_iter()
            .find(|parameter| parameter.name.eq_ignore_ascii_case(&symbol.name)),
        is_local: true,
    }
}

fn member_parameters(member: &ModuleMember) -> Vec<Parameter> {
    match member {
        ModuleMember::Procedure { parameters, .. } | ModuleMember::Property { parameters, .. } => {
            parameters.clone()
        }
        _ => Vec::new(),
    }
}

/// Every module-level declaration matching the folded name, in declaration
/// order. Property Get/Let/Set accessors of the same name collapse into one
/// candidate (the `Get` accessor when present, else `Let`, else `Set`).
/// Public so the workspace indexer can reuse the identical grouping.
pub fn module_level_candidates(module: &Module, folded: &str) -> Vec<ResolvedSymbol> {
    let mut candidates: Vec<ResolvedSymbol> = Vec::new();
    // Property accessor groups by folded name, filled while walking members.
    let mut accessors: HashMap<String, Vec<ResolvedSymbol>> = HashMap::new();
    for member in &module.members {
        let candidate = match member {
            ModuleMember::Procedure {
                name,
                is_function,
                visibility,
                is_static,
                parameters,
                return_type_text,
                start_line,
                start_column,
                end_line,
                end_column,
                ..
            } => Some(ResolvedSymbol {
                name: name.clone(),
                kind: if *is_function {
                    SymbolKind::Function
                } else {
                    SymbolKind::Procedure
                },
                visibility: *visibility,
                container: Some(String::from("(module)")),
                start_line: *start_line,
                start_column: *start_column,
                end_line: *end_line,
                end_column: *end_column,
                parameters: parameters.clone(),
                return_type_text: return_type_text.clone(),
                type_text: None,
                default_text: None,
                is_constant: false,
                is_static: *is_static,
                accessor_kind: None,
                parameter: None,
                is_local: false,
            }),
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
                ..
            } => {
                let folded_name = name.to_ascii_lowercase();
                accessors
                    .entry(folded_name)
                    .or_default()
                    .push(ResolvedSymbol {
                        name: name.clone(),
                        kind: match property_kind {
                            PropertyKind::Get => SymbolKind::PropertyGet,
                            PropertyKind::Let => SymbolKind::PropertyLet,
                            PropertyKind::Set => SymbolKind::PropertySet,
                        },
                        visibility: *visibility,
                        container: Some(String::from("(module)")),
                        start_line: *start_line,
                        start_column: *start_column,
                        end_line: *end_line,
                        end_column: *end_column,
                        parameters: parameters.clone(),
                        return_type_text: return_type_text.clone(),
                        type_text: None,
                        default_text: None,
                        is_constant: false,
                        is_static: false,
                        accessor_kind: Some(*property_kind),
                        parameter: None,
                        is_local: false,
                    });
                None
            }
            ModuleMember::Variable {
                name,
                is_constant,
                visibility,
                is_static,
                type_text,
                start_line,
                start_column,
                end_line,
                end_column,
                ..
            } => Some(ResolvedSymbol {
                name: name.clone(),
                kind: if *is_constant {
                    SymbolKind::Constant
                } else {
                    SymbolKind::Variable
                },
                visibility: *visibility,
                container: None,
                start_line: *start_line,
                start_column: *start_column,
                end_line: *end_line,
                end_column: *end_column,
                parameters: Vec::new(),
                return_type_text: None,
                type_text: type_text.clone(),
                default_text: None,
                is_constant: *is_constant,
                is_static: *is_static,
                accessor_kind: None,
                parameter: None,
                is_local: false,
            }),
            ModuleMember::TypeDefinition {
                name,
                visibility,
                start_line,
                start_column,
                end_line,
                end_column,
                ..
            } => Some(type_or_enum(
                name,
                *visibility,
                SymbolKind::Type,
                *start_line,
                *start_column,
                *end_line,
                *end_column,
            )),
            ModuleMember::Enumeration {
                name,
                visibility,
                members,
                start_line,
                start_column,
                end_line,
                end_column,
                ..
            } => {
                let mut candidate = type_or_enum(
                    name,
                    *visibility,
                    SymbolKind::Enum,
                    *start_line,
                    *start_column,
                    *end_line,
                    *end_column,
                );
                candidate.type_text = Some(format!("{} members", members.len()));
                Some(candidate)
            }
            ModuleMember::Declare {
                name,
                visibility,
                start_line,
                start_column,
                end_line,
                end_column,
                ..
            } => Some(ResolvedSymbol {
                name: name.clone(),
                kind: SymbolKind::Function,
                visibility: *visibility,
                container: None,
                start_line: *start_line,
                start_column: *start_column,
                end_line: *end_line,
                end_column: *end_column,
                parameters: Vec::new(),
                return_type_text: None,
                type_text: None,
                default_text: None,
                is_constant: false,
                is_static: false,
                accessor_kind: None,
                parameter: None,
                is_local: false,
            }),
            ModuleMember::Event {
                name,
                visibility,
                start_line,
                start_column,
                end_line,
                end_column,
                ..
            } => Some(ResolvedSymbol {
                name: name.clone(),
                kind: SymbolKind::Event,
                visibility: *visibility,
                container: None,
                start_line: *start_line,
                start_column: *start_column,
                end_line: *end_line,
                end_column: *end_column,
                parameters: Vec::new(),
                return_type_text: None,
                type_text: None,
                default_text: None,
                is_constant: false,
                is_static: false,
                accessor_kind: None,
                parameter: None,
                is_local: false,
            }),
            _ => None,
        };
        if let Some(candidate) = candidate
            && candidate.name.to_ascii_lowercase() == folded
        {
            candidates.push(candidate);
        }
    }
    // Property accessor group: one candidate from the grouped accessors. A
    // duplicate accessor kind (parser-warned) yields multiple candidates.
    if let Some(grouped) = accessors.get(folded)
        && !grouped.is_empty()
    {
        let preferred = [PropertyKind::Get, PropertyKind::Let, PropertyKind::Set]
            .iter()
            .find_map(|kind| {
                let matches: Vec<ResolvedSymbol> = grouped
                    .iter()
                    .filter(|symbol| symbol.accessor_kind == Some(*kind))
                    .cloned()
                    .collect();
                if matches.is_empty() {
                    None
                } else {
                    // The first occurrence of this accessor kind; more
                    // than one is a parser-warned duplicate.
                    Some(matches)
                }
            });
        match preferred {
            Some(mut occurrences) => {
                let first = occurrences.remove(0);
                candidates.insert(0, first);
                for duplicate in occurrences {
                    candidates.insert(1, duplicate);
                }
            }
            None => candidates.extend(grouped.iter().cloned()),
        }
    }
    candidates
}

fn type_or_enum(
    name: &str,
    visibility: Visibility,
    kind: SymbolKind,
    start_line: u32,
    start_column: u32,
    end_line: u32,
    end_column: u32,
) -> ResolvedSymbol {
    ResolvedSymbol {
        name: name.to_string(),
        kind,
        visibility,
        container: None,
        start_line,
        start_column,
        end_line,
        end_column,
        parameters: Vec::new(),
        return_type_text: None,
        type_text: None,
        default_text: None,
        is_constant: false,
        is_static: false,
        accessor_kind: None,
        parameter: None,
        is_local: false,
    }
}

/// Deterministic display label for a parameter, e.g.
/// `Optional ByVal caption As String = "Untitled"`.
pub fn parameter_label(parameter: &Parameter) -> String {
    if parameter.is_param_array {
        return format!("ParamArray {}()", parameter.name);
    }
    let mut label = String::new();
    if parameter.is_optional {
        label.push_str("Optional ");
    }
    if parameter.is_byval {
        label.push_str("ByVal ");
    }
    if parameter.is_byref {
        label.push_str("ByRef ");
    }
    label.push_str(&parameter.name);
    if parameter.is_array {
        label.push_str("()");
    }
    if let Some(type_text) = &parameter.type_text
        && !type_text.is_empty()
    {
        label.push_str(" As ");
        label.push_str(type_text);
    }
    if let Some(default_text) = &parameter.default_text
        && !default_text.is_empty()
    {
        label.push_str(" = ");
        label.push_str(default_text);
    }
    label
}

/// Deterministic display label for a callable or value symbol. Truncated on a
/// character boundary at `maximum` code points.
pub fn display_label(resolved: &ResolvedSymbol, maximum: usize) -> String {
    let label = match resolved.kind {
        SymbolKind::Procedure
        | SymbolKind::Function
        | SymbolKind::PropertyGet
        | SymbolKind::PropertyLet
        | SymbolKind::PropertySet => callable_label(resolved),
        SymbolKind::Variable | SymbolKind::Constant => {
            let mut label = String::new();
            push_visibility(&mut label, resolved.visibility);
            if resolved.is_static {
                label.push_str("Static ");
            }
            label.push_str(if resolved.is_constant {
                "Const "
            } else {
                "Dim "
            });
            label.push_str(&resolved.name);
            if let Some(type_text) = &resolved.type_text
                && !type_text.is_empty()
            {
                label.push_str(" As ");
                label.push_str(type_text);
            }
            if let Some(default_text) = &resolved.default_text
                && !default_text.is_empty()
            {
                label.push_str(" = ");
                label.push_str(default_text);
            }
            label
        }
        SymbolKind::Type => {
            let mut label = String::new();
            push_visibility(&mut label, resolved.visibility);
            label.push_str("Type ");
            label.push_str(&resolved.name);
            label
        }
        SymbolKind::Enum => {
            let mut label = String::new();
            push_visibility(&mut label, resolved.visibility);
            label.push_str("Enum ");
            label.push_str(&resolved.name);
            if let Some(members) = &resolved.type_text {
                label.push_str(" (");
                label.push_str(members);
                label.push(')');
            }
            label
        }
        SymbolKind::Event => {
            let mut label = String::new();
            push_visibility(&mut label, resolved.visibility);
            label.push_str("Event ");
            label.push_str(&resolved.name);
            label
        }
        SymbolKind::Parameter => {
            let mut label = String::new();
            if let Some(parameter) = &resolved.parameter {
                label.push_str(&parameter_label(parameter));
            } else {
                label.push_str(&resolved.name);
                if let Some(type_text) = &resolved.type_text
                    && !type_text.is_empty()
                {
                    label.push_str(" As ");
                    label.push_str(type_text);
                }
            }
            label
        }
        _ => resolved.name.clone(),
    };
    truncate_chars(&label, maximum)
}

fn callable_label(resolved: &ResolvedSymbol) -> String {
    let mut label = String::new();
    match resolved.kind {
        SymbolKind::PropertyGet | SymbolKind::PropertyLet | SymbolKind::PropertySet => {
            push_visibility(&mut label, resolved.visibility);
            let accessor = match resolved.accessor_kind {
                Some(PropertyKind::Get) => "Get",
                Some(PropertyKind::Let) => "Let",
                Some(PropertyKind::Set) => "Set",
                None => "Get",
            };
            label.push_str("Property ");
            label.push_str(accessor);
            label.push(' ');
        }
        SymbolKind::Function => {
            push_visibility(&mut label, resolved.visibility);
            if resolved.is_static {
                label.push_str("Static ");
            }
            label.push_str("Function ");
        }
        _ => {
            push_visibility(&mut label, resolved.visibility);
            if resolved.is_static {
                label.push_str("Static ");
            }
            label.push_str("Sub ");
        }
    }
    label.push_str(&resolved.name);
    label.push('(');
    let parts: Vec<String> = resolved.parameters.iter().map(parameter_label).collect();
    label.push_str(&parts.join(", "));
    label.push(')');
    if let Some(return_type_text) = &resolved.return_type_text
        && !return_type_text.is_empty()
    {
        label.push_str(" As ");
        label.push_str(return_type_text);
    }
    label
}

fn push_visibility(label: &mut String, visibility: Visibility) {
    match visibility {
        Visibility::Public => label.push_str("Public "),
        Visibility::Private => label.push_str("Private "),
        Visibility::Global => label.push_str("Global "),
        Visibility::Friend => label.push_str("Friend "),
        Visibility::None => {}
    }
}

/// Truncate to `maximum` code points on a char boundary.
pub fn truncate_chars(text: &str, maximum: usize) -> String {
    if text.chars().count() <= maximum {
        return text.to_string();
    }
    text.chars().take(maximum).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_source;

    fn resolved(source: &str, line: u32, name: &str) -> Resolution {
        resolve_at(&parse_source(source), line, name)
    }

    #[test]
    fn locals_shadow_module_level_names() {
        let source = "Dim count As Long\r\nSub Main()\r\nDim count As Long\r\nEnd Sub\r\n";
        // Inside Main: the local shadows the module variable.
        match resolved(source, 3, "count") {
            Resolution::Resolved(symbol) => {
                assert!(symbol.is_local);
                assert_eq!(symbol.container.as_deref(), Some("Main"));
                assert_eq!(symbol.type_text.as_deref(), Some("Long"));
            }
            other => panic!("expected local, got {other:?}"),
        }
        // Outside Main: the module-level variable.
        match resolved(source, 1, "count") {
            Resolution::Resolved(symbol) => {
                assert!(!symbol.is_local);
            }
            other => panic!("expected module-level, got {other:?}"),
        }
    }

    #[test]
    fn parameters_resolve_within_their_procedure() {
        let source = "Sub F(ByVal count As Long)\r\ncount = 1\r\nEnd Sub\r\n";
        match resolved(source, 2, "count") {
            Resolution::Resolved(symbol) => {
                assert_eq!(symbol.kind, SymbolKind::Parameter);
                assert_eq!(symbol.container.as_deref(), Some("F"));
                assert_eq!(symbol.type_text.as_deref(), Some("Long"));
            }
            other => panic!("expected parameter, got {other:?}"),
        }
    }

    #[test]
    fn resolution_is_case_insensitive() {
        let source = "Sub Main()\r\nEnd Sub\r\n";
        match resolved(source, 2, "MAIN") {
            Resolution::Resolved(symbol) => assert_eq!(symbol.name, "Main"),
            other => panic!("expected case-insensitive hit, got {other:?}"),
        }
    }

    #[test]
    fn duplicate_names_resolve_as_ambiguous_with_all_candidates() {
        let source = "Sub Foo()\r\nEnd Sub\r\nSub Foo()\r\nEnd Sub\r\n";
        match resolved(source, 4, "foo") {
            Resolution::Ambiguous(candidates) => assert_eq!(candidates.len(), 2),
            other => panic!("expected ambiguity, got {other:?}"),
        }
    }

    #[test]
    fn property_accessors_resolve_as_one_symbol() {
        let source = "Property Get Caption() As String\r\nEnd Property\r\nProperty Let Caption(v As String)\r\nEnd Property\r\n";
        match resolved(source, 5, "caption") {
            Resolution::Resolved(symbol) => {
                assert_eq!(symbol.kind, SymbolKind::PropertyGet);
                assert_eq!(symbol.accessor_kind, Some(PropertyKind::Get));
            }
            other => panic!("expected a single property symbol, got {other:?}"),
        }
    }

    #[test]
    fn unresolved_names_stay_unresolved() {
        let source = "Sub Main()\r\nEnd Sub\r\n";
        assert_eq!(resolved(source, 2, "missing"), Resolution::Unresolved);
        assert_eq!(resolved(source, 2, ""), Resolution::Unresolved);
    }

    #[test]
    fn incomplete_source_still_resolves_parseable_declarations() {
        // The Sub is unterminated; recovery keeps the declaration usable.
        let source = "Sub Broken()\r\nx = 1\r\n";
        match resolved(source, 2, "broken") {
            Resolution::Resolved(symbol) => assert_eq!(symbol.kind, SymbolKind::Procedure),
            other => panic!("expected recovery-resolved symbol, got {other:?}"),
        }
    }

    #[test]
    fn visibility_and_labels_are_deterministic() {
        let source = "Private Sub DoThing(Optional ByVal count As Long = 1)\r\nEnd Sub\r\n";
        match resolved(source, 2, "dothing") {
            Resolution::Resolved(symbol) => {
                assert_eq!(symbol.visibility, Visibility::Private);
                assert_eq!(
                    display_label(&symbol, 512),
                    "Private Sub DoThing(Optional ByVal count As Long = 1)"
                );
            }
            other => panic!("expected procedure, got {other:?}"),
        }
    }

    #[test]
    fn labels_are_truncated_on_char_boundaries() {
        let source = "Sub Main()\r\nEnd Sub\r\n";
        if let Resolution::Resolved(symbol) = resolved(source, 2, "main") {
            assert!(display_label(&symbol, 5).chars().count() <= 5);
        } else {
            panic!("expected resolution");
        }
    }
}
