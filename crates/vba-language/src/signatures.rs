//! Token-aware signature-help context extraction.
//!
//! Given the token stream and a caret position, finds the call containing the
//! caret and computes the callee plus the active parameter index. The scan is
//! token-aware, not a comma count over raw text: string literals are single
//! tokens (their commas never count), nested calls are handled with paren
//! depth, `_` line continuations are crossed, statement boundaries (`:` and
//! real newlines) stop the scan, and named arguments (`x:=`) are detected and
//! resolved against the callee's parameters by the caller.

use crate::lexer::{Token, TokenKind, lex};

/// The extracted call context at the caret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureContext {
    /// The callee name exactly as written (resolution folds it).
    pub callee: String,
    /// The line of the callee token (resolution is position-relative).
    pub callee_line: u32,
    /// Number of depth-0 commas between the call opening and the caret.
    pub comma_index: usize,
    /// The named-argument name when the caret is inside a `name:=value`
    /// argument, as written.
    pub named_argument: Option<String>,
}

/// Extract the call context at a 1-based line and 0-based UTF-16 column.
/// Returns `None` when the caret is not inside a call argument list.
pub fn signature_context(
    text: &str,
    tokens: &[Token],
    line: u32,
    utf16_column: u32,
) -> Option<SignatureContext> {
    if tokens.is_empty() {
        return None;
    }
    let column = char_column_for_line(text, line, utf16_column);
    let caret = token_index_at(tokens, line, column);
    // The true caret position in the lexer's coordinate space; counting is
    // position-based so carets past tokens (typing the next argument) behave.
    let caret_position = (line, column);

    // Phase 1: walk backward to the unmatched "(" containing the caret.
    match backward_open(tokens, caret) {
        Some(open_index) => {
            let callee = callee_before_open(tokens, open_index)?;
            let comma_index = count_commas(tokens, open_index + 1, caret_position);
            let named_argument = named_argument_at(tokens, open_index, caret_position);
            Some(SignatureContext {
                callee,
                callee_line: callee_line_for_callee(tokens, open_index),
                comma_index,
                named_argument,
            })
        }
        None => paren_less_statement_context(tokens, caret, caret_position),
    }
}

/// Convert a 0-based UTF-16 column on a 1-based line to a 0-based code-point
/// column (the lexer's coordinate space), deterministically.
pub fn char_column_for_line(text: &str, line: u32, utf16_column: u32) -> u32 {
    let line_text = text
        .lines()
        .nth(line.saturating_sub(1) as usize)
        .unwrap_or("");
    let mut units = 0u32;
    let mut chars = 0u32;
    for character in line_text.chars() {
        if units >= utf16_column {
            break;
        }
        units += character.len_utf16() as u32;
        chars += 1;
    }
    chars
}

/// The token index containing the caret, or the next token after it
/// (whitespace positions map to the following token; positions past the last
/// token map to the last token).
fn token_index_at(tokens: &[Token], line: u32, column: u32) -> usize {
    if let Some(index) = tokens.iter().position(|token| {
        (token.start_line, token.start_column) <= (line, column)
            && (line, column) < (token.end_line, token.end_column)
    }) {
        return index;
    }
    if let Some(index) = tokens
        .iter()
        .position(|token| (token.start_line, token.start_column) >= (line, column))
    {
        return index;
    }
    tokens.len().saturating_sub(1)
}

/// Walk backward from `caret` to the unmatched "(" whose argument list
/// contains the caret. Stops at statement boundaries (real newlines,
/// conditional-compilation tokens, top-level `:` that is not a named-argument
/// colon). A caret sitting on a closing paren, or past the end of a line (the
/// caret maps to the newline token), is treated as inside the preceding call.
fn backward_open(tokens: &[Token], caret: usize) -> Option<usize> {
    let mut index = caret;
    if matches!(
        tokens[index].kind,
        TokenKind::Newline | TokenKind::ConditionalToken
    ) && index > 0
    {
        // Caret at end of line: the call context is on this line.
        index -= 1;
    }
    if tokens[index].kind == TokenKind::Separator && tokens[index].text == ")" {
        if index == 0 {
            return None;
        }
        index -= 1;
    }
    let mut depth = 0usize;
    loop {
        let token = &tokens[index];
        match token.kind {
            TokenKind::Separator => match token.text.as_str() {
                ")" => depth += 1,
                "(" => {
                    if depth == 0 {
                        return Some(index);
                    }
                    depth -= 1;
                }
                ":" => {
                    // Named-argument colon (`x:=`) is part of the argument
                    // list; any other colon is a statement separator.
                    let followed_by_equals = tokens
                        .get(index + 1)
                        .map(|next| next.kind == TokenKind::Operator && next.text == "=")
                        .unwrap_or(false);
                    if !followed_by_equals {
                        return None;
                    }
                }
                _ => {}
            },
            TokenKind::Newline | TokenKind::ConditionalToken => return None,
            _ => {}
        }
        if index == 0 {
            return None;
        }
        index -= 1;
    }
}

/// The callee token immediately before the call's open paren; `Call Foo(...)`
/// resolves to `Foo`.
fn callee_before_open(tokens: &[Token], open_index: usize) -> Option<String> {
    if open_index == 0 {
        return None;
    }
    let token = &tokens[open_index - 1];
    match token.kind {
        TokenKind::Identifier => Some(token.text.clone()),
        TokenKind::Keyword => {
            if token.text_matches("call") {
                tokens
                    .get(open_index.wrapping_sub(2))
                    .filter(|previous| previous.kind == TokenKind::Identifier)
                    .map(|previous| previous.text.clone())
            } else {
                Some(token.text.clone())
            }
        }
        _ => None,
    }
}

fn callee_line_for_callee(tokens: &[Token], open_index: usize) -> u32 {
    if open_index == 0 {
        return tokens.first().map(|token| token.start_line).unwrap_or(1);
    }
    tokens[open_index - 1].start_line
}

/// Depth-0 commas before the caret position, scanning forward from `from`.
/// Position-based: a caret past a comma (typing the next argument) counts it;
/// a caret on an earlier token does not.
fn count_commas(tokens: &[Token], from: usize, caret_position: (u32, u32)) -> usize {
    let mut commas = 0usize;
    let mut depth = 0usize;
    for token in tokens.iter().skip(from) {
        if (token.start_line, token.start_column) >= caret_position {
            break;
        }
        if token.kind == TokenKind::Separator {
            match token.text.as_str() {
                "(" => depth += 1,
                ")" => depth = depth.saturating_sub(1),
                "," if depth == 0 => commas += 1,
                _ => {}
            }
        }
    }
    commas
}

/// Detect a `name:=` argument at the caret's argument segment: the segment
/// starts after the last depth-0 comma (or the call's open paren).
fn named_argument_at(
    tokens: &[Token],
    open_index: usize,
    caret_position: (u32, u32),
) -> Option<String> {
    let mut segment_start = open_index + 1;
    let mut depth = 0usize;
    for (offset, token) in tokens.iter().enumerate().skip(open_index + 1) {
        if (token.start_line, token.start_column) >= caret_position {
            break;
        }
        if token.kind == TokenKind::Separator {
            match token.text.as_str() {
                "(" => depth += 1,
                ")" => depth = depth.saturating_sub(1),
                "," if depth == 0 => segment_start = offset + 1,
                _ => {}
            }
        }
    }
    let name = tokens.get(segment_start)?;
    if name.kind != TokenKind::Identifier {
        return None;
    }
    let colon = tokens.get(segment_start + 1)?;
    let equals = tokens.get(segment_start + 2)?;
    if colon.kind == TokenKind::Separator
        && colon.text == ":"
        && equals.kind == TokenKind::Operator
        && equals.text == "="
    {
        return Some(name.text.clone());
    }
    None
}

/// Paren-less call handling (`MsgBox "a", "b"`, `Debug.Print x, y`) and the
/// `Call Foo 1, 2` shape: locate the logical statement start, walk the dotted
/// callee chain, and reject assignments (`=` not part of `:=`).
fn paren_less_statement_context(
    tokens: &[Token],
    caret: usize,
    caret_position: (u32, u32),
) -> Option<SignatureContext> {
    // Statement start: after the last real boundary before the caret.
    let mut start = 0usize;
    for index in (0..caret).rev() {
        let token = &tokens[index];
        let is_boundary = token.kind == TokenKind::Newline
            || token.kind == TokenKind::ConditionalToken
            || (token.kind == TokenKind::Separator
                && token.text == ":"
                && !tokens
                    .get(index + 1)
                    .map(|next| next.kind == TokenKind::Operator && next.text == "=")
                    .unwrap_or(false));
        if is_boundary {
            start = index + 1;
            break;
        }
    }
    if start >= tokens.len() || start > caret {
        return None;
    }
    // Optional `Call` keyword.
    let mut cursor = start;
    if tokens[cursor].kind == TokenKind::Keyword && tokens[cursor].text_matches("call") {
        cursor += 1;
    }
    // Dotted callee chain: `obj.Method args` -> callee `Method`.
    while cursor + 1 < tokens.len()
        && tokens[cursor].kind == TokenKind::Identifier
        && tokens[cursor + 1].kind == TokenKind::Separator
        && tokens[cursor + 1].text == "."
    {
        cursor += 2;
    }
    let callee_token = tokens.get(cursor)?;
    if callee_token.kind != TokenKind::Identifier {
        return None;
    }
    // Reject assignments: a top-level `=` that is not part of `:=` between the
    // callee and the caret means this is not a call.
    for index in cursor + 1..caret.min(tokens.len()) {
        let token = &tokens[index];
        if token.kind == TokenKind::Operator && token.text == "=" {
            let previous_is_colon = tokens
                .get(index.wrapping_sub(1))
                .map(|previous| previous.kind == TokenKind::Separator && previous.text == ":")
                .unwrap_or(false);
            if !previous_is_colon {
                return None;
            }
        }
        if token.kind == TokenKind::Separator && token.text == "(" {
            return None;
        }
    }
    let comma_index = count_commas(tokens, cursor + 1, caret_position);
    // Named argument detection for paren-less calls: the segment after the
    // last depth-0 comma may still start with `name:=`.
    let named_argument = {
        let mut segment_start = cursor + 1;
        for (offset, token) in tokens.iter().enumerate().skip(cursor + 1) {
            if (token.start_line, token.start_column) >= caret_position {
                break;
            }
            if token.kind == TokenKind::Separator && token.text == "," {
                segment_start = offset + 1;
            }
        }

        tokens
            .get(segment_start)
            .filter(|name| name.kind == TokenKind::Identifier)
            .and_then(|name| {
                let colon = tokens.get(segment_start + 1)?;
                let equals = tokens.get(segment_start + 2)?;
                if colon.kind == TokenKind::Separator
                    && colon.text == ":"
                    && equals.kind == TokenKind::Operator
                    && equals.text == "="
                {
                    Some(name.text.clone())
                } else {
                    None
                }
            })
    };
    Some(SignatureContext {
        callee: callee_token.text.clone(),
        callee_line: callee_token.start_line,
        comma_index,
        named_argument,
    })
}

/// Convenience wrapper that lexes the text first.
pub fn signature_context_for_text(
    text: &str,
    line: u32,
    utf16_column: u32,
) -> Option<SignatureContext> {
    let tokens = lex(text);
    signature_context(text, &tokens, line, utf16_column)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(source: &str, line: u32, utf16_column: u32) -> Option<SignatureContext> {
        signature_context_for_text(source, line, utf16_column)
    }

    fn expect(source: &str, line: u32, utf16_column: u32) -> SignatureContext {
        context(source, line, utf16_column).expect("expected a call context")
    }

    #[test]
    fn empty_argument_lists() {
        let source = "Sub Main()\r\nFoo()\r\nEnd Sub\r\n";
        let context = expect(source, 2, 5); // caret just after "Foo()"
        assert_eq!(context.callee, "Foo");
        assert_eq!(context.comma_index, 0);
        assert!(context.named_argument.is_none());
    }

    #[test]
    fn first_and_subsequent_arguments() {
        let source = "Foo(1, 2, 3)\r\n";
        assert_eq!(expect(source, 1, 4).comma_index, 0); // on "1"
        assert_eq!(expect(source, 1, 7).comma_index, 1); // on "2"
        assert_eq!(expect(source, 1, 10).comma_index, 2); // on "3"
        // Trailing comma: the next argument is active.
        let source = "Foo(1, )\r\n";
        assert_eq!(expect(source, 1, 8).comma_index, 1);
    }

    #[test]
    fn nested_function_calls_select_the_inner_call() {
        let source = "Foo(Bar(1, x), y)\r\n";
        let context = expect(source, 1, 11); // caret on "x"
        assert_eq!(context.callee, "Bar");
        assert_eq!(context.comma_index, 1);
        let context = expect(source, 1, 16); // caret on "y"
        assert_eq!(context.callee, "Foo");
        assert_eq!(context.comma_index, 1);
    }

    #[test]
    fn commas_inside_string_literals_do_not_split_arguments() {
        let source = "Foo(\"a,b,c\", x)\r\n";
        let context = expect(source, 1, 14); // caret on "x"
        assert_eq!(context.callee, "Foo");
        assert_eq!(context.comma_index, 1);
    }

    #[test]
    fn named_arguments_are_detected() {
        let source = "Foo(count:=1)\r\n";
        let context = expect(source, 1, 5); // caret on "count"
        assert_eq!(context.named_argument.as_deref(), Some("count"));
        let source = "Foo(count:=1, name:=2)\r\n";
        let context = expect(source, 1, 14); // caret inside the second arg
        assert_eq!(context.named_argument.as_deref(), Some("name"));
        assert_eq!(context.comma_index, 1);
    }

    #[test]
    fn vba_call_syntax_resolves_the_callee_after_call() {
        let source = "Call Foo(1, 2)\r\n";
        let context = expect(source, 1, 13); // caret on "2"
        assert_eq!(context.callee, "Foo");
        assert_eq!(context.comma_index, 1);
    }

    #[test]
    fn calls_without_parentheses() {
        let source = "MsgBox \"a\", b\r\n";
        let context = expect(source, 1, 12); // caret on "b"
        assert_eq!(context.callee, "MsgBox");
        assert_eq!(context.comma_index, 1);
        // Dotted member call without parens.
        let source = "Debug.Print x, y\r\n";
        let context = expect(source, 1, 16); // caret on "y"
        assert_eq!(context.callee, "Print");
        assert_eq!(context.comma_index, 1);
    }

    #[test]
    fn assignments_are_not_calls() {
        let source = "x = 1\r\n";
        assert_eq!(context(source, 1, 5), None);
        // Named-argument colons do not count as assignment equals.
        let source = "Foo(count:=1)\r\n";
        assert!(context(source, 1, 5).is_some());
    }

    #[test]
    fn line_continuations_are_crossed() {
        let source = "Foo(1, _\r\n2, )\r\n";
        let context = expect(source, 2, 1); // caret on "2" on line 2
        assert_eq!(context.callee, "Foo");
        assert_eq!(context.comma_index, 1);
    }

    #[test]
    fn incomplete_expressions_still_resolve_the_call() {
        let source = "Foo(1, "; // EOF mid argument list
        let context = expect(source, 1, 7);
        assert_eq!(context.callee, "Foo");
        assert_eq!(context.comma_index, 1);
    }

    #[test]
    fn statement_separators_bound_the_scan() {
        let source = "x = 1: Foo(2, )\r\n";
        let context = expect(source, 1, 13); // caret on the second arg of Foo
        assert_eq!(context.callee, "Foo");
    }

    #[test]
    fn utf16_columns_map_across_non_bmp_characters() {
        // A surrogate pair before the caret: the UTF-16 column exceeds the
        // code-point column by exactly one.
        let source = "' \\u{1F600} comment\r\nFoo(1, )\r\n";
        // UTF-16 column 7 on line 2 must map to code-point column 6.
        let context = expect(source, 2, 7);
        assert_eq!(context.callee, "Foo");
        assert_eq!(context.comma_index, 1);
    }

    #[test]
    fn caret_outside_any_call_returns_none() {
        let source = "Dim x As Long\r\n";
        assert_eq!(context(source, 1, 2), None);
    }
}
