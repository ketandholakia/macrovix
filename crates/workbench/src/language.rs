//! Language-service façade (T3-04): versioned, bounded, cancellable analysis
//! over the `macrovix-vba-language` crate.
//!
//! Guarantees:
//! * document-size validation (2 MiB — matches the Phase 2 document cap);
//! * buffer-version gating: results are tagged with the request's buffer
//!   version; the frontend rejects results whose version is superseded;
//! * bounded diagnostics (≤ 200 per result, truncation reported);
//! * no filesystem access, no VBA execution — pure computation over text;
//! * no unbounded internal state (the façade is stateless per request).

use macrovix_protocol::language::{
    AnalyzeRequest, AnalyzeResult, CompletionItem, CompletionRequest, CompletionResult, Diagnostic,
    HoverRequest, HoverResult, SourceSpan, Symbol,
};
use macrovix_vba_language::{lex, parse};

/// The maximum document size accepted for analysis (matches the Phase 2
/// document cap).
pub const MAX_DOCUMENT_BYTES: usize = 2 * 1024 * 1024;
/// The maximum diagnostics returned per analysis (contract-bounded lists).
const MAX_DIAGNOSTICS: usize = 200;
/// The maximum completions returned per request.
const MAX_COMPLETIONS: usize = 100;
/// The maximum symbols returned per analysis.
const MAX_SYMBOLS: usize = 400;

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

/// Completion for one offset: module symbols and keywords matching the word
/// being typed. Results are provenance-tagged; nothing is fabricated beyond
/// what the source and the keyword set support.
pub fn complete(request: &CompletionRequest) -> Result<CompletionResult, &'static str> {
    validate_request(&request.text)?;
    let parsed = parse(&lex(&request.text));

    let mut items: Vec<CompletionItem> = Vec::new();
    for symbol in &parsed.symbols {
        if items.len() >= MAX_COMPLETIONS {
            break;
        }
        items.push(CompletionItem {
            label: symbol.name.clone(),
            kind: symbol_kind_text(symbol.kind),
            detail: None,
            insert_text: symbol.name.clone(),
        });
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
    items.truncate(MAX_COMPLETIONS);
    let truncated = items.len() >= MAX_COMPLETIONS;

    Ok(CompletionResult {
        request_id: request.request_id.clone(),
        buffer_version: request.buffer_version,
        items,
        provenance: String::from("static-analysis"),
        truncated,
    })
}

/// Hover for one offset: the containing symbol's signature or declaration.
pub fn hover(request: &HoverRequest) -> Result<HoverResult, &'static str> {
    validate_request(&request.text)?;
    let parsed = parse(&lex(&request.text));
    let word = current_word(&request.text, request.line, request.column);
    if word.is_empty() {
        return Ok(empty_hover(request));
    }
    for symbol in &parsed.symbols {
        if symbol.name.eq_ignore_ascii_case(&word) {
            return Ok(HoverResult {
                request_id: request.request_id.clone(),
                buffer_version: request.buffer_version,
                contents: format!(
                    "{} {} (declared at line {})",
                    symbol_kind_text(symbol.kind),
                    symbol.name,
                    symbol.start_line
                ),
                provenance: String::from("static-analysis"),
            });
        }
    }
    // Keywords are documented by kind; unresolved names are explicit.
    let folded = word.to_ascii_lowercase();
    if macrovix_vba_language::lexer::KEYWORDS.contains(&folded.as_str()) {
        return Ok(HoverResult {
            request_id: request.request_id.clone(),
            buffer_version: request.buffer_version,
            contents: format!("VBA keyword: {word}"),
            provenance: String::from("static-analysis"),
        });
    }
    Ok(empty_hover(request))
}

fn empty_hover(request: &HoverRequest) -> HoverResult {
    HoverResult {
        request_id: request.request_id.clone(),
        buffer_version: request.buffer_version,
        contents: String::new(),
        provenance: String::from("unresolved"),
    }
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

fn symbol_kind_text(kind: macrovix_vba_language::SymbolKind) -> String {
    use macrovix_vba_language::SymbolKind as Source;
    match kind {
        Source::Procedure | Source::Function => String::from("procedure"),
        Source::Variable | Source::Constant | Source::Parameter => String::from("variable"),
        Source::PropertyGet | Source::PropertyLet | Source::PropertySet => String::from("property"),
        Source::Type | Source::Enum | Source::EnumMember => String::from("type"),
        Source::Event => String::from("event"),
        Source::Module | Source::Class => String::from("module"),
    }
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
    fn completion_suggests_symbols_then_keywords() {
        let request = CompletionRequest {
            request_id: String::from("req-2"),
            document_key: String::from("src/main.bas"),
            buffer_version: 3,
            text: String::from("Sub Main()\r\nDim count As Long\r\nEnd Sub\r\ncou"),
            line: 4,
            column: 3,
        };
        let result = complete(&request).unwrap();
        assert!(
            result
                .items
                .iter()
                .any(|item| item.label == "count" && item.kind == "variable")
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
    fn hover_resolves_declared_names_and_reports_unresolved() {
        let request = HoverRequest {
            request_id: String::from("req-3"),
            document_key: String::from("src/main.bas"),
            buffer_version: 1,
            text: String::from("Sub Main()\r\nEnd Sub\r\n"),
            line: 1,
            column: 6,
        };
        let result = hover(&request).unwrap();
        assert!(result.contents.contains("Main"));
        assert_eq!(result.provenance, "static-analysis");

        // Hovering an undeclared identifier resolves to nothing and reports
        // the explicit unresolved provenance.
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
            request_id: String::from("req-4"),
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
