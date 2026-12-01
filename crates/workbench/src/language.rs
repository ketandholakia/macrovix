//! Language-service façade (T3-04/T3-05): versioned, bounded analysis,
//! scope-aware completion, hover and signature help over the
//! `macrovix-vba-language` crate.
//!
//! Guarantees:
//! * document-size validation (2 MiB — matches the Phase 2 document cap);
//! * buffer-version gating: results are tagged with the request's buffer
//!   version; the frontend rejects results whose version is superseded;
//! * bounded diagnostics (≤ 200 per result, truncation reported) and bounded
//!   completion/signature result lists;
//! * no filesystem access, no VBA execution — pure computation over text;
//! * stateless per request; parse success and semantic resolution are
//!   distinct (provenance `static-analysis` versus `unresolved`).

use crate::language_index::WorkspaceIndex;
use macrovix_protocol::language::{
    AnalyzeRequest, AnalyzeResult, CompletionItem, CompletionRequest, CompletionResult, Diagnostic,
    HoverRequest, HoverResult, SignatureHelpRequest, SignatureHelpResult, SignatureInformation,
    SignatureParameter, SourceSpan, Symbol,
};
use macrovix_vba_language::resolution::visible_names;
use macrovix_vba_language::signatures::signature_context;
use macrovix_vba_language::{
    Resolution, SymbolKind, display_label, lex, parameter_label, parse, resolve_at,
};
use std::collections::HashSet;

/// The maximum document size accepted for analysis (matches the Phase 2
/// document cap).
pub const MAX_DOCUMENT_BYTES: usize = 2 * 1024 * 1024;
/// The maximum diagnostics returned per analysis (contract-bounded lists).
const MAX_DIAGNOSTICS: usize = 200;
/// The maximum completions returned per request.
const MAX_COMPLETIONS: usize = 100;
/// The maximum symbols returned per analysis.
const MAX_SYMBOLS: usize = 400;
/// The maximum hover text length (contract bound).
const MAX_HOVER_CHARS: usize = 2048;

/// Validate an analysis request's size bounds before any parsing.
pub fn validate_request(text: &str) -> Result<(), &'static str> {
    if text.len() > MAX_DOCUMENT_BYTES {
        return Err("The document exceeds the 2 MiB analysis size limit.");
    }
    Ok(())
}

/// Run the full analysis for one buffer: diagnostics + module symbols,
/// version-tagged with the request identity.
pub fn analyze(request: &AnalyzeRequest) -> Result<AnalyzeResult, &'static str> {
    validate_request(&request.text)?;
    let parsed = parse(&lex(&request.text));

    let mut truncated = false;
    let mut diagnostics = Vec::new();
    for diagnostic in parsed.diagnostics.iter().take(MAX_DIAGNOSTICS) {
        diagnostics.push(Diagnostic {
            severity: map_severity(diagnostic.severity),
            code: diagnostic.code.clone(),
            message: diagnostic.message.clone(),
            span: span(
                diagnostic.start_line,
                diagnostic.start_column,
                diagnostic.end_line,
                diagnostic.end_column,
            ),
        });
    }
    if parsed.diagnostics.len() > MAX_DIAGNOSTICS {
        diagnostics.push(Diagnostic {
            severity: String::from("information"),
            code: String::from("VBA0199"),
            message: String::from(
                "Additional diagnostics truncated (the document reports more than 200 issues).",
            ),
            span: span(1, 0, 1, 0),
        });
        truncated = true;
    }

    let mut symbols = Vec::new();
    for symbol in parsed.symbols.iter().take(MAX_SYMBOLS) {
        symbols.push(Symbol {
            name: symbol.name.clone(),
            kind: map_symbol_kind(symbol.kind),
            span: span(
                symbol.start_line,
                symbol.start_column,
                symbol.end_line,
                symbol.end_column,
            ),
            container: symbol.container.clone(),
        });
    }
    if parsed.symbols.len() > MAX_SYMBOLS {
        truncated = true;
    }

    Ok(AnalyzeResult {
        request_id: request.request_id.clone(),
        document_key: request.document_key.clone(),
        buffer_version: request.buffer_version,
        diagnostics,
        symbols,
        truncated,
    })
}

/// Scope-aware completion at one offset: enclosing-procedure locals and
/// parameters (which shadow), then module-level declarations, then keywords
/// matching the word being typed. Provenance is `static-analysis` when any
/// analysis-backed item is produced, `unresolved` for an empty result.
pub fn complete(request: &CompletionRequest) -> Result<CompletionResult, &'static str> {
    complete_in(request, None)
}

/// Completion with optional cross-module augmentation from the workspace
/// index. The requesting document's own index entry is always excluded — its
/// unsaved editor buffer is the authoritative input for that document.
pub fn complete_in(
    request: &CompletionRequest,
    index: Option<&WorkspaceIndex>,
) -> Result<CompletionResult, &'static str> {
    validate_request(&request.text)?;
    let parsed = parse(&lex(&request.text));

    let mut items: Vec<CompletionItem> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for symbol in visible_names(&parsed, request.line) {
        if items.len() >= MAX_COMPLETIONS {
            break;
        }
        seen.insert(symbol.name.to_ascii_lowercase());
        items.push(CompletionItem {
            label: symbol.name.clone(),
            kind: symbol_kind_text(symbol.kind),
            detail: Some(display_label(&symbol, 128)),
            insert_text: symbol.name.clone(),
        });
    }
    if let Some(index) = index {
        let own = request.document_key.to_ascii_lowercase();
        for symbol in index.workspace_symbols("") {
            if items.len() >= MAX_COMPLETIONS {
                break;
            }
            if symbol.relative_path.to_ascii_lowercase() == own {
                continue;
            }
            if !symbol.project_visible() {
                continue;
            }
            if !seen.insert(symbol.name.to_ascii_lowercase()) {
                continue;
            }
            let resolved = symbol.to_resolved();
            items.push(CompletionItem {
                label: symbol.name.clone(),
                kind: symbol_kind_text(symbol.kind),
                detail: Some(display_label(&resolved, 128)),
                insert_text: symbol.name.clone(),
            });
        }
    }
    let word = current_word(&request.text, request.line, request.column);
    if !word.is_empty() {
        for keyword in macrovix_vba_language::lexer::KEYWORDS {
            if keyword.starts_with(&word.to_ascii_lowercase()) && items.len() < MAX_COMPLETIONS {
                items.push(CompletionItem {
                    label: (*keyword).to_string(),
                    kind: String::from("keyword"),
                    detail: None,
                    insert_text: (*keyword).to_string(),
                });
            }
        }
    }
    let truncated = items.len() >= MAX_COMPLETIONS;
    let provenance = if items.is_empty() {
        String::from("unresolved")
    } else {
        String::from("static-analysis")
    };

    Ok(CompletionResult {
        request_id: request.request_id.clone(),
        buffer_version: request.buffer_version,
        items,
        provenance,
        truncated,
    })
}

/// Scope-aware hover for one offset. Resolution distinguishes locals,
/// parameters and module-level declarations (case-insensitively) and reports
/// ambiguity explicitly; unresolved names fall back to keyword descriptions.
pub fn hover(request: &HoverRequest) -> Result<HoverResult, &'static str> {
    hover_in(request, None)
}

/// Hover with optional cross-module augmentation from the workspace index.
pub fn hover_in(
    request: &HoverRequest,
    index: Option<&WorkspaceIndex>,
) -> Result<HoverResult, &'static str> {
    validate_request(&request.text)?;
    let tokens = lex(&request.text);
    let parsed = parse(&tokens);
    let word = current_word(&request.text, request.line, request.column);
    if word.is_empty() {
        return Ok(empty_hover(request));
    }
    match resolve_at(&parsed, request.line, &word) {
        Resolution::Resolved(symbol) => Ok(HoverResult {
            request_id: request.request_id.clone(),
            buffer_version: request.buffer_version,
            contents: describe(&symbol),
            provenance: String::from("static-analysis"),
        }),
        Resolution::Ambiguous(candidates) => Ok(HoverResult {
            request_id: request.request_id.clone(),
            buffer_version: request.buffer_version,
            contents: describe_ambiguous(&candidates),
            provenance: String::from("static-analysis"),
        }),
        Resolution::Unresolved => {
            if let Some(index) = index {
                let candidates = index.lookup(&word);
                if candidates.len() == 1 {
                    return Ok(HoverResult {
                        request_id: request.request_id.clone(),
                        buffer_version: request.buffer_version,
                        contents: describe_indexed(&candidates[0]),
                        provenance: String::from("static-analysis"),
                    });
                }
                if candidates.len() > 1 {
                    return Ok(HoverResult {
                        request_id: request.request_id.clone(),
                        buffer_version: request.buffer_version,
                        contents: describe_ambiguous_indexed(&candidates),
                        provenance: String::from("static-analysis"),
                    });
                }
            }
            let folded = word.to_ascii_lowercase();
            if macrovix_vba_language::lexer::KEYWORDS.contains(&folded.as_str()) {
                return Ok(HoverResult {
                    request_id: request.request_id.clone(),
                    buffer_version: request.buffer_version,
                    contents: truncate_chars(&format!("VBA keyword: {word}"), MAX_HOVER_CHARS),
                    provenance: String::from("static-analysis"),
                });
            }
            Ok(empty_hover(request))
        }
    }
}

/// Signature help at one offset. Token-aware context extraction finds the
/// call; the authoritative resolver resolves the callee (case-insensitively,
/// scope-aware). Ambiguous callees produce every candidate with the
/// `ambiguous` flag — never a silent first pick. Unresolved callees produce
/// an empty, `unresolved` result.
pub fn signature(request: &SignatureHelpRequest) -> Result<SignatureHelpResult, &'static str> {
    signature_in(request, None)
}

/// Signature help with optional cross-module augmentation from the workspace
/// index.
pub fn signature_in(
    request: &SignatureHelpRequest,
    index: Option<&WorkspaceIndex>,
) -> Result<SignatureHelpResult, &'static str> {
    validate_request(&request.text)?;
    let tokens = lex(&request.text);
    let parsed = parse(&tokens);
    let empty = SignatureHelpResult {
        request_id: request.request_id.clone(),
        buffer_version: request.buffer_version,
        signatures: Vec::new(),
        active_signature: 0,
        active_parameter: 0,
        ambiguous: false,
        provenance: String::from("unresolved"),
    };
    let Some(context) = signature_context(&request.text, &tokens, request.line, request.column)
    else {
        return Ok(empty);
    };
    let resolution = resolve_at(&parsed, context.callee_line, &context.callee);
    let candidates = match resolution {
        Resolution::Resolved(symbol) => vec![symbol],
        Resolution::Ambiguous(candidates) => candidates,
        Resolution::Unresolved => match index {
            Some(index) => index
                .lookup(&context.callee)
                .iter()
                .map(|symbol| symbol.to_resolved())
                .collect(),
            None => return Ok(empty),
        },
    };
    let callables: Vec<_> = candidates
        .into_iter()
        .filter(|symbol| {
            matches!(
                symbol.kind,
                SymbolKind::Procedure
                    | SymbolKind::Function
                    | SymbolKind::PropertyGet
                    | SymbolKind::PropertyLet
                    | SymbolKind::PropertySet
                    | SymbolKind::Event
            )
        })
        .collect();
    if callables.is_empty() {
        return Ok(empty);
    }
    let signatures: Vec<SignatureInformation> = callables
        .iter()
        .map(|symbol| SignatureInformation {
            name: symbol.name.clone(),
            kind: symbol_kind_text(symbol.kind),
            label: display_label(symbol, 512),
            parameters: symbol
                .parameters
                .iter()
                .map(|parameter| SignatureParameter {
                    label: truncate_chars(&parameter_label(parameter), 255),
                    name: truncate_chars(&parameter.name, 255),
                    by_ref: parameter.is_byref,
                    is_optional: parameter.is_optional,
                    is_param_array: parameter.is_param_array,
                    is_array: parameter.is_array,
                    type_text: parameter
                        .type_text
                        .as_ref()
                        .map(|text| truncate_chars(text, 255)),
                    default_value: parameter
                        .default_text
                        .as_ref()
                        .map(|text| truncate_chars(text, 255)),
                })
                .collect(),
        })
        .collect();
    // Active parameter: a named argument resolves by folded name against the
    // active signature; otherwise the depth-0 comma index. Extra arguments
    // clamp into the last declared parameter (a ParamArray tail) and never
    // exceed the contract bound.
    let mut active_parameter = context.comma_index as u32;
    if let Some(index) = context.named_argument.as_deref().and_then(|named| {
        signatures[0]
            .parameters
            .iter()
            .position(|parameter| parameter.name.eq_ignore_ascii_case(named))
    }) {
        active_parameter = index as u32;
    }
    if let Some(last) = signatures[0].parameters.len().checked_sub(1) {
        active_parameter = active_parameter.min(last as u32).min(255);
    } else {
        active_parameter = 0;
    }
    Ok(SignatureHelpResult {
        request_id: request.request_id.clone(),
        buffer_version: request.buffer_version,
        active_signature: 0,
        active_parameter,
        ambiguous: signatures.len() > 1,
        provenance: String::from("static-analysis"),
        signatures,
    })
}

fn empty_hover(request: &HoverRequest) -> HoverResult {
    HoverResult {
        request_id: request.request_id.clone(),
        buffer_version: request.buffer_version,
        contents: String::new(),
        provenance: String::from("unresolved"),
    }
}

/// Hover text: the deterministic display label plus a scope note for
/// procedure-local symbols.
fn describe(symbol: &macrovix_vba_language::ResolvedSymbol) -> String {
    let mut text = display_label(symbol, 512);
    if symbol.is_local {
        if let Some(container) = &symbol.container {
            text.push_str(" — local to ");
            text.push_str(container);
        }
    } else if symbol.container.is_some() {
        text.push_str(" — module-level");
    }
    truncate_chars(&text, MAX_HOVER_CHARS)
}

fn describe_ambiguous(candidates: &[macrovix_vba_language::ResolvedSymbol]) -> String {
    let mut text = format!("Ambiguous name ({} declarations): ", candidates.len());
    for (index, symbol) in candidates.iter().enumerate().take(3) {
        if index > 0 {
            text.push_str("; ");
        }
        text.push_str(&display_label(symbol, 128));
    }
    if candidates.len() > 3 {
        text.push_str("; …");
    }
    truncate_chars(&text, MAX_HOVER_CHARS)
}

/// Cross-module hover text: the deterministic label plus the declaring
/// module identity.
fn describe_indexed(symbol: &crate::language_index::IndexedSymbol) -> String {
    let mut text = display_label(&symbol.to_resolved(), 512);
    text.push_str(" — in ");
    text.push_str(&symbol.module_name);
    text.push_str(" (");
    text.push_str(&symbol.relative_path);
    text.push(')');
    truncate_chars(&text, MAX_HOVER_CHARS)
}

fn describe_ambiguous_indexed(candidates: &[crate::language_index::IndexedSymbol]) -> String {
    let mut text = format!("Ambiguous name ({} declarations): ", candidates.len());
    for (index, symbol) in candidates.iter().enumerate().take(3) {
        if index > 0 {
            text.push_str("; ");
        }
        text.push_str(&display_label(&symbol.to_resolved(), 96));
        text.push_str(" (");
        text.push_str(&symbol.relative_path);
        text.push(')');
    }
    if candidates.len() > 3 {
        text.push_str("; …");
    }
    truncate_chars(&text, MAX_HOVER_CHARS)
}

/// The identifier being completed/hovered at a 1-based line and 0-based
/// UTF-16 column, extracted from the text.
fn current_word(text: &str, line: u32, column: u32) -> String {
    let requested_line = match text.lines().nth(line.saturating_sub(1) as usize) {
        Some(line) => line,
        None => return String::new(),
    };
    let units: Vec<u16> = requested_line.encode_utf16().collect();
    let column = (column as usize).min(units.len());
    let is_word_char = |unit: u16| -> bool {
        let c = char::from_u32(u32::from(unit)).unwrap_or('\0');
        c.is_ascii_alphanumeric() || c == '_'
    };
    let mut start = column;
    while start > 0 && is_word_char(units[start - 1]) {
        start -= 1;
    }
    let mut end = column;
    while end < units.len() && is_word_char(units[end]) {
        end += 1;
    }
    String::from_utf16_lossy(&units[start..end])
}

fn map_severity(severity: macrovix_vba_language::DiagnosticSeverity) -> String {
    match severity {
        macrovix_vba_language::DiagnosticSeverity::Error => String::from("error"),
        macrovix_vba_language::DiagnosticSeverity::Warning => String::from("warning"),
        macrovix_vba_language::DiagnosticSeverity::Information => String::from("information"),
        macrovix_vba_language::DiagnosticSeverity::Hint => String::from("hint"),
    }
}

fn map_symbol_kind(kind: macrovix_vba_language::SymbolKind) -> String {
    use macrovix_vba_language::SymbolKind as Source;
    match kind {
        Source::Module => String::from("module"),
        Source::Class => String::from("class"),
        Source::Procedure => String::from("procedure"),
        Source::Function => String::from("function"),
        Source::PropertyGet => String::from("property-get"),
        Source::PropertyLet => String::from("property-let"),
        Source::PropertySet => String::from("property-set"),
        Source::Variable => String::from("variable"),
        Source::Constant => String::from("constant"),
        Source::Type => String::from("type"),
        Source::Enum => String::from("enum"),
        Source::EnumMember => String::from("enum-member"),
        Source::Parameter => String::from("parameter"),
        Source::Event => String::from("event"),
    }
}

/// Contract-facing helpers for the command layer (T3-07): kind text and
/// deterministic display labels for indexed symbols.
pub fn symbol_kind_text_for(kind: SymbolKind) -> String {
    symbol_kind_text(kind)
}

pub fn display_label_for(
    resolved: &macrovix_vba_language::ResolvedSymbol,
    maximum: usize,
) -> String {
    display_label(resolved, maximum)
}

fn symbol_kind_text(kind: SymbolKind) -> String {
    match kind {
        SymbolKind::Procedure | SymbolKind::Function => String::from("procedure"),
        SymbolKind::Variable => String::from("variable"),
        SymbolKind::Constant => String::from("constant"),
        SymbolKind::Parameter => String::from("parameter"),
        SymbolKind::PropertyGet | SymbolKind::PropertyLet | SymbolKind::PropertySet => {
            String::from("property")
        }
        SymbolKind::Type | SymbolKind::Enum | SymbolKind::EnumMember => String::from("type"),
        SymbolKind::Event => String::from("event"),
        SymbolKind::Module | SymbolKind::Class => String::from("module"),
    }
}

fn truncate_chars(text: &str, maximum: usize) -> String {
    if text.chars().count() <= maximum {
        return text.to_string();
    }
    text.chars().take(maximum).collect()
}

fn span(start_line: u32, start_column: u32, end_line: u32, end_column: u32) -> SourceSpan {
    SourceSpan {
        start_line,
        start_column,
        end_line,
        end_column,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language_index::DocumentProvenance;

    fn analyze_request(text: &str) -> AnalyzeRequest {
        AnalyzeRequest {
            request_id: String::from("req-1"),
            document_key: String::from("src/main.bas"),
            buffer_version: 7,
            text: text.to_string(),
        }
    }

    #[test]
    fn analyze_returns_version_tagged_diagnostics_and_symbols() {
        let request = analyze_request("Sub Main()\r\nEnd Sub\r\n@@@@\r\n");
        let result = analyze(&request).unwrap();
        assert_eq!(result.buffer_version, 7);
        assert_eq!(result.document_key, "src/main.bas");
        assert!(
            result
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "VBA0002" || diagnostic.code == "VBA0001")
        );
        assert!(
            result
                .symbols
                .iter()
                .any(|symbol| symbol.name == "Main" && symbol.kind == "procedure")
        );
        assert!(!result.truncated);
    }

    #[test]
    fn oversized_documents_are_refused_before_parsing() {
        let request = analyze_request(&"x".repeat(MAX_DOCUMENT_BYTES + 1));
        let error = analyze(&request).expect_err("oversized documents must be refused");
        assert!(error.contains("2 MiB"));
    }

    #[test]
    fn completion_is_scope_aware_with_shadowing() {
        let request = CompletionRequest {
            request_id: String::from("req-2"),
            document_key: String::from("src/main.bas"),
            buffer_version: 3,
            text: String::from(
                "Dim count As Long\r\nSub Main()\r\nDim count As Long\r\nEnd Sub\r\ncou",
            ),
            line: 5,
            column: 3,
        };
        let result = complete(&request).unwrap();
        // Line 5 is outside Main: only the module-level variable is visible.
        let count_items: Vec<_> = result
            .items
            .iter()
            .filter(|item| item.label == "count")
            .collect();
        assert_eq!(count_items.len(), 1, "{:?}", result.items);
        assert_eq!(count_items[0].kind, "variable");

        // Inside Main the local shadows the module variable. The caret sits
        // on the local declaration's own identifier.
        let inside = CompletionRequest {
            line: 3,
            column: 12,
            ..request
        };
        let result = complete(&inside).unwrap();
        let count_items: Vec<_> = result
            .items
            .iter()
            .filter(|item| item.label == "count")
            .collect();
        assert_eq!(count_items.len(), 1, "{:?}", result.items);
        assert!(
            count_items[0]
                .detail
                .as_deref()
                .is_some_and(|detail| detail.contains("Dim count")),
            "{:?}",
            count_items[0]
        );
        assert!(
            result
                .items
                .iter()
                .any(|item| item.label == "Main" && item.kind == "procedure")
        );
        assert_eq!(result.provenance, "static-analysis");
    }

    #[test]
    fn completion_reports_unresolved_provenance_when_nothing_matches() {
        let request = CompletionRequest {
            request_id: String::from("req-2b"),
            document_key: String::from("src/main.bas"),
            buffer_version: 3,
            text: String::from("\r\n"),
            line: 2,
            column: 0,
        };
        let result = complete(&request).unwrap();
        assert!(result.items.is_empty());
        assert_eq!(result.provenance, "unresolved");
    }

    #[test]
    fn hover_resolves_scope_aware_symbols_and_reports_unresolved() {
        let request = HoverRequest {
            request_id: String::from("req-3"),
            document_key: String::from("src/main.bas"),
            buffer_version: 1,
            text: String::from(
                "Dim count As Long\r\nSub Main()\r\nDim count As String\r\nx = count\r\nEnd Sub\r\n",
            ),
            line: 4,
            column: 6,
        };
        let result = hover(&request).unwrap();
        assert_eq!(result.provenance, "static-analysis");
        assert!(
            result.contents.contains("Dim count As String"),
            "{}",
            result.contents
        );
        assert!(
            result.contents.contains("local to Main"),
            "{}",
            result.contents
        );

        // An undeclared identifier resolves to nothing and reports the
        // explicit unresolved provenance.
        let undeclared = HoverRequest {
            request_id: String::from("req-3b"),
            text: String::from("Sub Main()\r\nEnd Sub\r\nxyz\r\n"),
            line: 3,
            column: 1,
            ..request
        };
        let empty = hover(&undeclared).unwrap();
        assert!(empty.contents.is_empty());
        assert_eq!(empty.provenance, "unresolved");
    }

    #[test]
    fn hover_reports_ambiguity_instead_of_picking() {
        let request = HoverRequest {
            request_id: String::from("req-3c"),
            document_key: String::from("src/main.bas"),
            buffer_version: 1,
            text: String::from("Sub Foo()\r\nEnd Sub\r\nSub Foo()\r\nEnd Sub\r\nFoo\r\n"),
            line: 5,
            column: 1,
        };
        let result = hover(&request).unwrap();
        assert_eq!(result.provenance, "static-analysis");
        assert!(result.contents.contains("Ambiguous"), "{}", result.contents);
    }

    #[test]
    fn signature_help_resolves_the_callee_and_active_parameter() {
        let request = SignatureHelpRequest {
            request_id: String::from("req-4"),
            document_key: String::from("src/main.bas"),
            buffer_version: 1,
            text: String::from(
                "Sub DoThing(ByVal count As Long, Optional caption As String = \"x\")\r\nEnd Sub\r\nSub Main()\r\nDoThing(1, cap\r\nEnd Sub\r\n",
            ),
            line: 4,
            column: 12,
        };
        let result = signature(&request).unwrap();
        assert_eq!(result.provenance, "static-analysis");
        assert!(!result.ambiguous);
        assert_eq!(result.signatures.len(), 1);
        let signature = &result.signatures[0];
        assert_eq!(signature.name, "DoThing");
        assert_eq!(
            signature.label,
            "Sub DoThing(ByVal count As Long, Optional caption As String = \"x\")"
        );
        assert_eq!(signature.parameters.len(), 2);
        assert!(signature.parameters[0].label.starts_with("ByVal count"));
        assert!(signature.parameters[1].is_optional);
        assert_eq!(
            signature.parameters[1].default_value.as_deref(),
            Some("\"x\"")
        );
        assert_eq!(result.active_parameter, 1);
    }

    #[test]
    fn signature_help_resolves_named_arguments_by_name() {
        let request = SignatureHelpRequest {
            request_id: String::from("req-4b"),
            document_key: String::from("src/main.bas"),
            buffer_version: 1,
            text: String::from(
                "Sub DoThing(ByVal count As Long, ByVal caption As String)\r\nEnd Sub\r\nSub Main()\r\nDoThing(count:=1, caption:=\"x\"\r\nEnd Sub\r\n",
            ),
            line: 4,
            column: 9,
        };
        let result = signature(&request).unwrap();
        assert_eq!(result.active_parameter, 0, "{:?}", result.signatures);
    }

    #[test]
    fn signature_help_lists_ambiguous_candidates() {
        let request = SignatureHelpRequest {
            request_id: String::from("req-4c"),
            document_key: String::from("src/main.bas"),
            buffer_version: 1,
            text: String::from(
                "Sub Foo(a As Long)\r\nEnd Sub\r\nSub Foo(b As String)\r\nEnd Sub\r\nSub Main()\r\nFoo(1, \r\nEnd Sub\r\n",
            ),
            line: 6,
            column: 7,
        };
        let result = signature(&request).unwrap();
        assert_eq!(result.provenance, "static-analysis");
        assert!(result.ambiguous);
        assert_eq!(result.signatures.len(), 2);
        assert!(result.signatures[0].label.contains("a As Long"));
        assert!(result.signatures[1].label.contains("b As String"));
    }

    #[test]
    fn signature_help_reports_unresolved_callees() {
        let request = SignatureHelpRequest {
            request_id: String::from("req-4d"),
            document_key: String::from("src/main.bas"),
            buffer_version: 1,
            text: String::from("Sub Main()\r\nMissing(1, \r\nEnd Sub\r\n"),
            line: 2,
            column: 12,
        };
        let result = signature(&request).unwrap();
        assert_eq!(result.provenance, "unresolved");
        assert!(result.signatures.is_empty());
        assert!(!result.ambiguous);
    }

    #[test]
    fn signature_help_ignores_non_calls() {
        let request = SignatureHelpRequest {
            request_id: String::from("req-4e"),
            document_key: String::from("src/main.bas"),
            buffer_version: 1,
            text: String::from("Sub Main()\r\nx = 1\r\nEnd Sub\r\n"),
            line: 2,
            column: 5,
        };
        let result = signature(&request).unwrap();
        assert_eq!(result.provenance, "unresolved");
    }

    #[test]
    fn completion_augments_with_cross_module_symbols_from_the_index() {
        let mut index = WorkspaceIndex::new("ws-1").unwrap();
        index
            .update_document(
                "src/helpers.bas",
                "Public Sub SharedHelper()\r\nEnd Sub\r\nPrivate Sub HiddenHelper()\r\nEnd Sub\r\n",
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-1"),
                },
            )
            .unwrap();
        index
            .update_document(
                "src/thing.cls",
                "Sub ClassOnly()\r\nEnd Sub\r\n",
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-2"),
                },
            )
            .unwrap();
        let request = CompletionRequest {
            request_id: String::from("req-idx"),
            document_key: String::from("src/main.bas"),
            buffer_version: 2,
            text: String::from("Sub Main()\r\n  Shared\r\nEnd Sub\r\n"),
            line: 2,
            column: 9,
        };
        let result = complete_in(&request, Some(&index)).unwrap();
        // The public cross-module symbol is suggested...
        assert!(result.items.iter().any(|item| {
            item.label == "SharedHelper"
                && item
                    .detail
                    .as_deref()
                    .is_some_and(|detail| detail.contains("Public Sub SharedHelper"))
        }));
        // ...private and class-module-internal symbols are not.
        assert!(!result.items.iter().any(|item| item.label == "HiddenHelper"));
        assert!(!result.items.iter().any(|item| item.label == "ClassOnly"));
        assert_eq!(result.provenance, "static-analysis");

        // The requesting document's own index entry is excluded: its buffer
        // is authoritative.
        let mut index = WorkspaceIndex::new("ws-1").unwrap();
        index
            .update_document(
                "src/main.bas",
                "Public Sub OnDiskOnly()\r\nEnd Sub\r\n",
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-3"),
                },
            )
            .unwrap();
        let result = complete_in(&request, Some(&index)).unwrap();
        assert!(!result.items.iter().any(|item| item.label == "OnDiskOnly"));
    }

    #[test]
    fn hover_falls_back_to_cross_module_index_resolution() {
        let mut index = WorkspaceIndex::new("ws-1").unwrap();
        index
            .update_document(
                "src/helpers.bas",
                "Public Sub DoWork()\r\nEnd Sub\r\n",
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-1"),
                },
            )
            .unwrap();
        let request = HoverRequest {
            request_id: String::from("req-idx2"),
            document_key: String::from("src/main.bas"),
            buffer_version: 1,
            text: String::from("Sub Main()\r\n  DoWork\r\nEnd Sub\r\n"),
            line: 2,
            column: 4,
        };
        let result = hover_in(&request, Some(&index)).unwrap();
        assert_eq!(result.provenance, "static-analysis");
        assert!(
            result.contents.contains("Sub DoWork") && result.contents.contains("helpers"),
            "{}",
            result.contents
        );

        // Ambiguous cross-module names list every candidate.
        index
            .update_document(
                "src/other.bas",
                "Public Sub DoWork()\r\nEnd Sub\r\n",
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-2"),
                },
            )
            .unwrap();
        let result = hover_in(&request, Some(&index)).unwrap();
        assert!(
            result.contents.contains("Ambiguous name (2"),
            "{}",
            result.contents
        );
        assert!(result.contents.contains("helpers.bas"));
        assert!(result.contents.contains("other.bas"));
    }

    #[test]
    fn signature_help_falls_back_to_cross_module_procedures() {
        let mut index = WorkspaceIndex::new("ws-1").unwrap();
        index
            .update_document(
                "src/helpers.bas",
                "Public Function Add(ByVal a As Long, ByVal b As Long) As Long\r\nEnd Function\r\n",
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-1"),
                },
            )
            .unwrap();
        let request = SignatureHelpRequest {
            request_id: String::from("req-idx3"),
            document_key: String::from("src/main.bas"),
            buffer_version: 1,
            text: String::from("Sub Main()\r\n  Add(1, \r\nEnd Sub\r\n"),
            line: 2,
            column: 10,
        };
        let result = signature_in(&request, Some(&index)).unwrap();
        assert_eq!(result.provenance, "static-analysis");
        assert_eq!(result.signatures.len(), 1);
        assert_eq!(result.signatures[0].name, "Add");
        assert_eq!(
            result.signatures[0].label,
            "Public Function Add(ByVal a As Long, ByVal b As Long) As Long"
        );
        assert_eq!(result.active_parameter, 1);
    }

    #[test]
    fn empty_document_analyzes_cleanly() {
        let result = analyze(&analyze_request("")).unwrap();
        assert!(result.diagnostics.is_empty());
        assert!(result.symbols.is_empty());
    }

    #[test]
    fn utf16_columns_map_to_word_extraction() {
        // A multi-byte character before the word: UTF-16 column arithmetic must
        // still extract the identifier.
        let request = HoverRequest {
            request_id: String::from("req-5"),
            document_key: String::from("src/main.bas"),
            buffer_version: 1,
            text: String::from("' \u{e9} \u{dc}n\u{ef}code\nSub Main\n"),
            line: 2,
            column: 6,
        };
        let result = hover(&request).unwrap();
        assert!(result.contents.contains("Main"));
    }
}
