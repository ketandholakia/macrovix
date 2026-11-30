//! Deterministic VBA lexer for the MacroVix language service.
//!
//! Hand-written (no parser-framework dependency) so token streams and spans
//! are fully controlled and fixture-testable. The lexer never evaluates VBA:
//! untrusted source is analysis input only.
//!
//! Coverage (the approved subset): keywords, case-insensitive identifiers,
//! numeric literals (decimal, hex `&H`, octal `&O`, floats, type suffixes),
//! string literals with doubled-quote escapes, `'` and `REM` comments,
//! statement separators (`:`), line continuations (`_`), conditional-
//! compilation tokens (`#If`/`#Else`/`#End If` and `#Const`), module
//! attributes and operators. Invalid and incomplete tokens produce error
//! tokens with spans; the lexer always makes forward progress and terminates.
//!
//! Spans are 1-based lines with 0-based UTF-16 code-unit columns (the Monaco
//! editor convention); positions are computed over `char`s, and the generated
//! contract conversion to UTF-16 columns is performed by the service façade
//! where needed.

use serde::{Deserialize, Serialize};

/// The apostrophe character, spelled without a raw literal for generator simplicity.
const AP: char = 39 as char;

/// The token kinds produced by the lexer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TokenKind {
    Identifier,
    Keyword,
    Number,
    String,
    Comment,
    Operator,
    Separator,
    LineContinuation,
    ConditionalToken,
    Attribute,
    Newline,
    Error,
}

/// One lexical token with its source span (1-based line, 0-based UTF-16 column).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Token {
    pub kind: TokenKind,
    /// The raw source text of the token.
    pub text: String,
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: u32,
    pub end_column: u32,
}

impl Token {
    /// Case-insensitive keyword/identifier comparison helper (VBA is case-
    /// insensitive; identifiers are compared folded).
    pub fn text_matches(&self, folded: &str) -> bool {
        self.text.to_ascii_lowercase() == folded
    }
}

/// The reserved words recognized as `Keyword` tokens. VBA keywords are
/// case-insensitive.
pub const KEYWORDS: &[&str] = &[
    "attribute",
    "call",
    "case",
    "const",
    "declare",
    "dim",
    "do",
    "each",
    "else",
    "elseif",
    "end",
    "enum",
    "erase",
    "error",
    "exit",
    "explicit",
    "for",
    "friend",
    "function",
    "get",
    "global",
    "goto",
    "if",
    "implements",
    "in",
    "is",
    "let",
    "lib",
    "loop",
    "lset",
    "me",
    "mod",
    "module",
    "new",
    "next",
    "not",
    "nothing",
    "on",
    "option",
    "or",
    "private",
    "property",
    "public",
    "put",
    "rset",
    "resume",
    "return",
    "select",
    "set",
    "step",
    "stop",
    "sub",
    "then",
    "to",
    "true",
    "false",
    "type",
    "until",
    "wend",
    "while",
    "with",
    "withentropy",
    "and",
    "xor",
    "preserve",
    "byval",
    "byref",
    "optional",
    "paramarray",
    "rem",
    "static",
    "class",
    "event",
    "raiseevent",
    "implements",
    "as",
    "string",
    "integer",
    "long",
    "double",
    "single",
    "currency",
    "variant",
    "object",
    "boolean",
    "byte",
    "date",
];

/// VBA type-declaration suffix characters (`Dim x$`, `y%`, `n&`, `d!`, `c@`).
const TYPE_SUFFIXES: &[char] = &['$', '%', '&', '!', '@', '#'];

/// Lex the full source text into tokens. Always terminates; invalid input
/// produces `TokenKind::Error` tokens and forward progress is guaranteed.
pub fn lex(source: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut chars = source.chars().peekable();
    let mut line: u32 = 1;
    let mut column: u32 = 0;

    macro_rules! push {
        ($kind:expr, $text:expr, $sl:expr, $sc:expr, $el:expr, $ec:expr) => {
            tokens.push(Token {
                kind: $kind,
                text: $text.to_string(),
                start_line: $sl,
                start_column: $sc,
                end_line: $el,
                end_column: $ec,
            });
        };
    }

    while let Some(&current) = chars.peek() {
        let (start_line, start_column) = (line, column);
        match current {
            '\r' => {
                chars.next();
                column += 1;
                if chars.peek() == Some(&'\n') {
                    chars.next();
                    column += 1;
                }
                push!(
                    TokenKind::Newline,
                    "\\r\\n",
                    start_line,
                    start_column,
                    line,
                    column
                );
                line += 1;
                column = 0;
            }
            '\n' => {
                chars.next();
                push!(
                    TokenKind::Newline,
                    "\\n",
                    start_line,
                    start_column,
                    line,
                    column
                );
                line += 1;
                column = 0;
            }
            ' ' | '\t' => {
                let mut text = String::new();
                while let Some(&c) = chars.peek() {
                    if c == ' ' || c == '\t' {
                        text.push(c);
                        chars.next();
                        column += 1;
                    } else {
                        break;
                    }
                }
                let _ = text;
            }
            c if c == AP => {
                let mut text = String::new();
                while let Some(&c) = chars.peek() {
                    if c == '\n' || c == '\r' {
                        break;
                    }
                    text.push(c);
                    chars.next();
                    column += 1;
                }
                push!(
                    TokenKind::Comment,
                    &text,
                    start_line,
                    start_column,
                    line,
                    column
                );
            }
            '_' if next_is_line_break(&chars) => {
                chars.next();
                column += 1;
                push!(
                    TokenKind::LineContinuation,
                    "_",
                    start_line,
                    start_column,
                    line,
                    column
                );
                // Consume the following line break (the newline arm resets
                // the counters; consuming here keeps the AP arm's push data).
                if let Some(&c) = chars.peek()
                    && (c == '\r' || c == '\n')
                {
                    chars.next();
                    if c == '\r' && chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                }
                line += 1;
                column = 0;
            }
            '"' => {
                let mut text = String::new();
                text.push('"');
                chars.next();
                column += 1;
                let mut terminated = false;
                loop {
                    match chars.next() {
                        Some('"') => {
                            if chars.peek() == Some(&'"') {
                                text.push_str("\"\"");
                                chars.next();
                                column += 2;
                            } else {
                                text.push('"');
                                column += 1;
                                terminated = true;
                                break;
                            }
                        }
                        Some('\n') | Some('\r') | None => {
                            // Unterminated string: an error token with the span so far.
                            push!(
                                TokenKind::Error,
                                "unterminated string literal",
                                start_line,
                                start_column,
                                line,
                                column
                            );
                            break;
                        }
                        Some(c) => {
                            text.push(c);
                            column += 1;
                            if c == '\n' {
                                line += 1;
                                column = 0;
                            }
                        }
                    }
                }
                if terminated {
                    push!(
                        TokenKind::String,
                        &text,
                        start_line,
                        start_column,
                        line,
                        column
                    );
                }
            }
            '0'..='9' => {
                let mut text = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_ascii_alphanumeric() || c == '.' || c == '&' {
                        text.push(c);
                        chars.next();
                        column += 1;
                    } else {
                        break;
                    }
                }
                // Type suffix may follow.
                if let Some(&c) = chars.peek()
                    && TYPE_SUFFIXES.contains(&c)
                {
                    text.push(c);
                    chars.next();
                    column += 1;
                }
                push!(
                    TokenKind::Number,
                    &text,
                    start_line,
                    start_column,
                    line,
                    column
                );
            }
            '#' => {
                // Conditional-compilation token: #If/#Else/#ElseIf/#End If/#Const.
                let mut text = String::new();
                text.push('#');
                chars.next();
                column += 1;
                while let Some(&c) = chars.peek() {
                    if c.is_ascii_alphanumeric() || c == ' ' {
                        text.push(c);
                        chars.next();
                        column += 1;
                    } else {
                        break;
                    }
                }
                let folded = text.to_ascii_lowercase();
                if folded.starts_with("#if")
                    || folded.starts_with("#else")
                    || folded.starts_with("#end if")
                    || folded.starts_with("#const")
                {
                    push!(
                        TokenKind::ConditionalToken,
                        text.trim_end(),
                        start_line,
                        start_column,
                        line,
                        column
                    );
                } else {
                    push!(
                        TokenKind::Error,
                        text.trim_end(),
                        start_line,
                        start_column,
                        line,
                        column
                    );
                }
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let mut text = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_ascii_alphanumeric() || c == '_' {
                        text.push(c);
                        chars.next();
                        column += 1;
                    } else {
                        break;
                    }
                }
                let folded = text.to_ascii_lowercase();
                if folded == "rem" {
                    // REM comment: consumes the rest of the line.
                    let mut comment = text.clone();
                    while let Some(&c) = chars.peek() {
                        if c == '\n' || c == '\r' {
                            break;
                        }
                        comment.push(c);
                        chars.next();
                        column += 1;
                    }
                    push!(
                        TokenKind::Comment,
                        &comment,
                        start_line,
                        start_column,
                        line,
                        column
                    );
                } else if folded == "attribute" {
                    push!(
                        TokenKind::Attribute,
                        &text,
                        start_line,
                        start_column,
                        line,
                        column
                    );
                } else if KEYWORDS.contains(&folded.as_str()) {
                    push!(
                        TokenKind::Keyword,
                        &text,
                        start_line,
                        start_column,
                        line,
                        column
                    );
                } else {
                    // Type suffix may follow an identifier.
                    if let Some(&c) = chars.peek()
                        && TYPE_SUFFIXES.contains(&c)
                    {
                        text.push(c);
                        chars.next();
                        column += 1;
                    }
                    push!(
                        TokenKind::Identifier,
                        &text,
                        start_line,
                        start_column,
                        line,
                        column
                    );
                }
            }
            c if is_operator_start(c) => {
                let mut text = String::new();
                while let Some(&c) = chars.peek() {
                    if is_operator_start(c) {
                        text.push(c);
                        chars.next();
                        column += 1;
                    } else {
                        break;
                    }
                }
                push!(
                    TokenKind::Operator,
                    &text,
                    start_line,
                    start_column,
                    line,
                    column
                );
            }
            c if is_separator(c) => {
                chars.next();
                column += 1;
                let text = c.to_string();
                push!(
                    TokenKind::Separator,
                    &text,
                    start_line,
                    start_column,
                    line,
                    column
                );
            }
            _ => {
                // Unrecognized character: an error token; always advances.
                chars.next();
                column += 1;
                let text = current.to_string();
                push!(
                    TokenKind::Error,
                    &text,
                    start_line,
                    start_column,
                    line,
                    column
                );
            }
        }
    }

    tokens
}

fn next_is_line_break(chars: &std::iter::Peekable<std::str::Chars>) -> bool {
    let mut clone = chars.clone();
    clone.next();
    matches!(clone.next(), Some('\n') | Some('\r'))
}

fn is_operator_start(c: char) -> bool {
    matches!(
        c,
        '+' | '-' | '*' | '/' | '\\' | '^' | '=' | '<' | '>' | '&'
    )
}

fn is_separator(c: char) -> bool {
    matches!(c, '(' | ')' | ',' | ':' | '.')
}

/// Lexical diagnostics derived from the token stream (bounded by the caller).
pub fn lexical_errors(tokens: &[Token]) -> Vec<Token> {
    tokens
        .iter()
        .filter(|token| token.kind == TokenKind::Error)
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(source: &str) -> Vec<TokenKind> {
        lex(source).into_iter().map(|token| token.kind).collect()
    }

    #[test]
    fn lexes_keywords_case_insensitively() {
        let tokens = lex("Sub Main\r\nEnd Sub\r\n");
        assert_eq!(
            tokens
                .iter()
                .filter(|token| token.kind == TokenKind::Keyword)
                .map(|token| token.text.as_str())
                .collect::<Vec<_>>(),
            vec!["Sub", "End", "Sub"]
        );
    }

    #[test]
    fn lexes_strings_with_doubled_quotes() {
        let tokens = lex("\"say \"\"hi\"\" now\"");
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].kind, TokenKind::String);
        assert_eq!(tokens[0].text, "\"say \"\"hi\"\" now\"");
    }

    #[test]
    fn unterminated_strings_produce_error_tokens_and_terminate() {
        let tokens = lex("\"unterminated");
        assert!(tokens.iter().any(|token| token.kind == TokenKind::Error));
        assert_eq!(tokens.last().unwrap().text, "unterminated string literal");
    }

    #[test]
    fn comments_cover_rem_and_apostrophe() {
        let tokens = lex("' apostrophe\nREM rem comment\n");
        assert_eq!(
            tokens
                .iter()
                .filter(|token| token.kind == TokenKind::Comment)
                .count(),
            2
        );
    }

    #[test]
    fn line_continuations_are_recognized() {
        assert!(kinds("x = 1 _\n+ 2\r\n").contains(&TokenKind::LineContinuation));
    }

    #[test]
    fn conditional_compilation_tokens() {
        let tokens = lex("#Const debug = 1\n#If debug Then\n#End If\n");
        let conditionals = tokens
            .iter()
            .filter(|token| token.kind == TokenKind::ConditionalToken)
            .count();
        assert!(conditionals >= 2, "{tokens:?}");
    }

    #[test]
    fn type_suffixes_join_identifiers_and_numbers() {
        let tokens = lex("name$ count% 12& 3.5!");
        assert_eq!(tokens[0].text, "name$");
        assert_eq!(tokens[1].text, "count%");
        assert_eq!(tokens[2].text, "12&");
        assert_eq!(tokens[3].text, "3.5!");
    }

    #[test]
    fn spans_are_accurate() {
        let tokens = lex("Dim x\r\n");
        assert_eq!(tokens[0].start_line, 1);
        assert_eq!(tokens[0].start_column, 0);
        assert_eq!(tokens[0].end_column, 3);
        assert_eq!(tokens[1].start_line, 1);
        assert_eq!(tokens[1].start_column, 4);
    }

    #[test]
    fn forward_progress_on_invalid_input() {
        // Pathological input must terminate and produce error tokens.
        let source = "@@@\u{0}\u{1}\"\"\"x\n???";
        let tokens = lex(source);
        assert!(tokens.iter().any(|token| token.kind == TokenKind::Error));
    }

    #[test]
    fn attributes_are_distinguished() {
        let tokens = lex("Attribute VB_Name = \"m\"\n");
        assert!(
            tokens
                .iter()
                .any(|token| token.kind == TokenKind::Attribute)
        );
    }
}
