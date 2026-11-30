//! Hand-written recursive-descent VBA parser with error recovery.
//!
//! Produces a serde-serializable AST and positioned diagnostics. Every parse
//! terminates: recursion depth is bounded, and error recovery always consumes
//! input (the recovery synchronizes at statement/declaration keywords and
//! newline tokens). Unsupported constructs are recorded as `unsupported`
//! diagnostics — never as confirmed semantic errors, since qualification of
//! full VBA grammar coverage is out of scope.

use crate::lexer::{Token, TokenKind};
use serde::{Deserialize, Serialize};

/// Maximum parser recursion depth (procedure/block nesting). Bounded for
/// guaranteed termination on pathological input.
const MAX_DEPTH: u32 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Information,
    Hint,
}

/// A positioned diagnostic. Spans are 1-based lines with 0-based UTF-16
/// columns (the Monaco convention).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Diagnostic {
    pub severity: DiagnosticSeverity,
    pub code: String,
    pub message: String,
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: u32,
    pub end_column: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SymbolKind {
    Module,
    Class,
    Procedure,
    Function,
    PropertyGet,
    PropertyLet,
    PropertySet,
    Variable,
    Constant,
    Type,
    Enum,
    EnumMember,
    Parameter,
    Event,
}

/// A declared or defined symbol with its defining span.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub container: Option<String>,
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: u32,
    pub end_column: u32,
}

/// One member inside a parsed module.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ModuleMember {
    Procedure {
        name: String,
        is_function: bool,
        is_static: bool,
        is_public: bool,
        parameters: Vec<Parameter>,
        has_return_type: bool,
        body_lines: u32,
    },
    Property {
        name: String,
        property_kind: PropertyKind,
        parameters: Vec<Parameter>,
    },
    Variable {
        name: String,
        is_constant: bool,
        type_text: Option<String>,
    },
    TypeDefinition {
        name: String,
        members: usize,
    },
    Enumeration {
        name: String,
        members: Vec<String>,
    },
    OptionStatement {
        text: String,
    },
    Declare {
        name: String,
    },
    Event {
        name: String,
    },
    Unsupported {
        /// The statement keyword that was recognized but not modeled.
        text: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PropertyKind {
    Get,
    Let,
    Set,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Parameter {
    pub name: String,
    pub is_optional: bool,
    pub is_byval: bool,
}

/// A parsed module: attributes, options, members and the diagnostics
/// accumulated during recovery.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Module {
    pub attributes: Vec<String>,
    pub options: Vec<String>,
    pub members: Vec<ModuleMember>,
    pub diagnostics: Vec<Diagnostic>,
    pub symbols: Vec<Symbol>,
    /// True when the parser hit the recursion bound or an unrecoverable state.
    pub truncated: bool,
}

/// Parse the token stream into a module with error recovery.
pub fn parse(tokens: &[Token]) -> Module {
    Parser {
        tokens,
        position: 0,
        depth: 0,
        diagnostics: Vec::new(),
        symbols: Vec::new(),
        attributes: Vec::new(),
        options: Vec::new(),
        members: Vec::new(),
        truncated: false,
    }
    .parse_module()
}

struct Parser<'a> {
    tokens: &'a [Token],
    position: usize,
    depth: u32,
    diagnostics: Vec<Diagnostic>,
    symbols: Vec<Symbol>,
    attributes: Vec<String>,
    options: Vec<String>,
    members: Vec<ModuleMember>,
    truncated: bool,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.position)
    }

    fn advance(&mut self) -> Option<&'a Token> {
        let token = self.tokens.get(self.position);
        if token.is_some() {
            self.position += 1;
        }
        token
    }

    fn error_at(&mut self, token: &Token, code: &str, message: &str) {
        if self.diagnostics.len() < MAX_DIAGNOSTICS {
            self.diagnostics.push(Diagnostic {
                severity: DiagnosticSeverity::Error,
                code: code.to_string(),
                message: message.to_string(),
                start_line: token.start_line,
                start_column: token.start_column,
                end_line: token.end_line,
                end_column: token.end_column,
            });
        }
    }

    fn span_symbol(
        &self,
        name: String,
        kind: SymbolKind,
        container: Option<String>,
        token: &Token,
    ) -> Symbol {
        Symbol {
            name,
            kind,
            container,
            start_line: token.start_line,
            start_column: token.start_column,
            end_line: token.end_line,
            end_column: token.end_column,
        }
    }

    fn parse_module(mut self) -> Module {
        let module_name = self
            .tokens
            .first()
            .map(|_| String::from("(module)"))
            .unwrap_or_default();
        let _ = module_name;
        while self.position < self.tokens.len() {
            if self.truncated {
                break;
            }
            let token = match self.peek() {
                Some(token) => token.clone(),
                None => break,
            };
            match token.kind {
                TokenKind::Attribute => {
                    self.advance();
                    let text = self.take_statement_text();
                    self.attributes.push(text);
                }
                TokenKind::Keyword
                    if token.text_matches("option")
                        && self
                            .tokens
                            .get(self.position + 1)
                            .map(|next| next.kind == TokenKind::Keyword)
                            .unwrap_or(false) =>
                {
                    self.advance();
                    let option_text = self.take_statement_text();
                    self.options.push(option_text);
                }
                TokenKind::Newline | TokenKind::Comment | TokenKind::ConditionalToken => {
                    self.advance();
                }
                TokenKind::Keyword
                    if token.text_matches("private")
                        || token.text_matches("public")
                        || token.text_matches("global")
                        || token.text_matches("static") =>
                {
                    self.parse_declaration(&token, true);
                }
                TokenKind::Keyword
                    if token.text_matches("sub")
                        || token.text_matches("function")
                        || token.text_matches("property")
                        || token.text_matches("const")
                        || token.text_matches("dim")
                        || token.text_matches("type")
                        || token.text_matches("enum")
                        || token.text_matches("declare")
                        || token.text_matches("event") =>
                {
                    self.parse_declaration(&token, false);
                }
                TokenKind::Error => {
                    self.error_at(&token, "VBA0001", "Unrecognized token in module scope.");
                    self.advance();
                }
                _ => {
                    // Recovery: record and skip to the next newline so the
                    // parser resynchronizes at the next statement.
                    self.error_at(
                        &token,
                        "VBA0002",
                        "Unexpected token at module scope; statement skipped.",
                    );
                    self.skip_to_statement_boundary();
                }
            }
        }
        Module {
            attributes: self.attributes,
            options: self.options,
            members: self.members,
            diagnostics: self.diagnostics,
            symbols: self.symbols,
            truncated: self.truncated,
        }
    }

    /// Consume up to and including the next newline (the recovery
    /// synchronization point).
    fn skip_to_statement_boundary(&mut self) {
        while let Some(token) = self.peek() {
            if token.kind == TokenKind::Newline {
                self.advance();
                return;
            }
            self.advance();
        }
    }

    /// Take the raw text up to (not including) the next newline as one
    /// statement's source text.
    fn take_statement_text(&mut self) -> String {
        let mut text = String::new();
        while let Some(token) = self.peek() {
            if token.kind == TokenKind::Newline {
                self.advance();
                break;
            }
            text.push_str(&token.text);
            text.push(' ');
            self.advance();
        }
        text.trim_end().to_string()
    }

    fn parse_declaration(&mut self, keyword: &Token, had_visibility: bool) {
        let _ = had_visibility;
        if self.depth >= MAX_DEPTH {
            self.truncated = true;
            return;
        }
        let folded = keyword.text.to_ascii_lowercase();
        match folded.as_str() {
            "sub" | "function" => self.parse_procedure(&folded),
            "property" => self.parse_property(),
            "const" | "dim" => self.parse_variable_or_constant(&folded, None),
            "type" => self.parse_type_definition(),
            "enum" => self.parse_enumeration(),
            "declare" => {
                self.advance();
                let name = self.take_statement_text();
                self.members
                    .push(ModuleMember::Declare { name: name.clone() });
                if let Some(first) = name.split_whitespace().next() {
                    self.symbols.push(self.span_symbol(
                        first.to_string(),
                        SymbolKind::Function,
                        None,
                        keyword,
                    ));
                }
            }
            "event" => {
                self.advance();
                let name = self.take_statement_text();
                self.members
                    .push(ModuleMember::Event { name: name.clone() });
                self.symbols
                    .push(self.span_symbol(name, SymbolKind::Event, None, keyword));
            }
            "private" | "public" | "global" | "static" => {
                // Visibility keyword: re-dispatch on the next keyword.
                self.advance();
                if let Some(next) = self.peek() {
                    let next = next.clone();
                    if matches!(next.kind, TokenKind::Keyword | TokenKind::Attribute)
                        && matches!(
                            next.text.to_ascii_lowercase().as_str(),
                            "sub"
                                | "function"
                                | "property"
                                | "const"
                                | "dim"
                                | "type"
                                | "enum"
                                | "declare"
                                | "event"
                        )
                    {
                        self.parse_declaration(&next, true);
                        return;
                    }
                }
                self.error_at(
                    keyword,
                    "VBA0003",
                    "Visibility keyword without a declaration.",
                );
                self.skip_to_statement_boundary();
            }
            _ => {
                self.error_at(keyword, "VBA0004", "Unhandled declaration keyword.");
                self.skip_to_statement_boundary();
            }
        }
    }

    fn parse_procedure(&mut self, folded: &str) {
        // "sub"/"function" keyword.
        self.advance();
        let name_token = match self.peek() {
            Some(token)
                if token.kind == TokenKind::Identifier || token.kind == TokenKind::Keyword =>
            {
                token.clone()
            }
            other => {
                if let Some(token) = other {
                    self.error_at(token, "VBA0005", "Procedure name expected.");
                }
                self.skip_to_statement_boundary();
                return;
            }
        };
        self.advance();
        let is_function = folded == "function";
        let parameters = self.parse_parameter_list();
        let has_return_type = self.has_as_clause();
        self.skip_procedure_body(&name_token.text);
        let container = String::from("(module)");
        self.symbols.push(self.span_symbol(
            name_token.text.clone(),
            if is_function {
                SymbolKind::Function
            } else {
                SymbolKind::Procedure
            },
            Some(container.clone()),
            &name_token,
        ));
        self.members.push(ModuleMember::Procedure {
            name: name_token.text.clone(),
            is_function,
            is_static: false,
            is_public: false,
            parameters,
            has_return_type,
            body_lines: 0,
        });
    }

    fn parse_property(&mut self) {
        self.advance(); // "property"
        let kind_token = match self.peek() {
            Some(token) if token.kind == TokenKind::Keyword => token.clone(),
            other => {
                if let Some(token) = other {
                    self.error_at(token, "VBA0006", "Property kind (Get/Let/Set) expected.");
                }
                self.skip_to_statement_boundary();
                return;
            }
        };
        self.advance();
        let property_kind = match kind_token.text.to_ascii_lowercase().as_str() {
            "get" => PropertyKind::Get,
            "let" => PropertyKind::Let,
            _ => PropertyKind::Set,
        };
        let name_token = match self.peek() {
            Some(token)
                if token.kind == TokenKind::Identifier || token.kind == TokenKind::Keyword =>
            {
                token.clone()
            }
            other => {
                if let Some(token) = other {
                    self.error_at(token, "VBA0007", "Property name expected.");
                }
                self.skip_to_statement_boundary();
                return;
            }
        };
        self.advance();
        let parameters = self.parse_parameter_list();
        let _ = self.has_as_clause();
        self.skip_procedure_body(&name_token.text);
        let symbol_kind = match property_kind {
            PropertyKind::Get => SymbolKind::PropertyGet,
            PropertyKind::Let => SymbolKind::PropertyLet,
            PropertyKind::Set => SymbolKind::PropertySet,
        };
        self.symbols.push(self.span_symbol(
            name_token.text.clone(),
            symbol_kind,
            Some(String::from("(module)")),
            &name_token,
        ));
        self.members.push(ModuleMember::Property {
            name: name_token.text.clone(),
            property_kind,
            parameters,
        });
    }

    fn parse_parameter_list(&mut self) -> Vec<Parameter> {
        let mut parameters = Vec::new();
        // Optional "(" name [As type] [,...] ")" — recover on mismatch.
        let open = match self.peek() {
            Some(token) if token.kind == TokenKind::Separator && token.text == "(" => token.clone(),
            _ => return parameters,
        };
        self.advance();
        loop {
            match self.peek() {
                Some(token) if token.kind == TokenKind::Separator && token.text == ")" => {
                    self.advance();
                    break;
                }
                Some(token)
                    if token.kind == TokenKind::Identifier || token.kind == TokenKind::Keyword =>
                {
                    let name = token.text.clone();
                    let name_token = token.clone();
                    let is_optional = matches!(
                        self.tokens.get(self.position.saturating_sub(1)),
                        Some(previous)
                            if previous.kind == TokenKind::Keyword
                                && previous.text_matches("optional"),
                    );
                    let is_byval = matches!(
                        self.tokens.get(self.position.saturating_sub(2)),
                        Some(previous)
                            if previous.kind == TokenKind::Keyword
                                && previous.text_matches("byval"),
                    );
                    self.advance();
                    parameters.push(Parameter {
                        name,
                        is_optional,
                        is_byval,
                    });
                    self.symbols.push(self.span_symbol(
                        name_token.text.clone(),
                        SymbolKind::Parameter,
                        None,
                        &name_token,
                    ));
                    if let Some(next) = self.peek()
                        && next.kind == TokenKind::Separator
                        && next.text == ","
                    {
                        self.advance();
                    }
                }
                Some(token) => {
                    self.error_at(token, "VBA0008", "Parameter expected.");
                    self.advance();
                }
                None => {
                    self.error_at(&open, "VBA0009", "Unterminated parameter list.");
                    break;
                }
            }
        }
        parameters
    }

    fn has_as_clause(&mut self) -> bool {
        // "As type" may follow; consume it so it does not confuse recovery.
        let mut has = false;
        if let Some(token) = self.peek()
            && token.kind == TokenKind::Keyword
            && token.text_matches("as")
        {
            self.advance();
            has = true;
            if let Some(next) = self.peek()
                && matches!(
                    next.kind,
                    TokenKind::Identifier | TokenKind::Keyword | TokenKind::Error
                )
            {
                self.advance();
            }
        }
        has
    }

    /// Skip tokens until the matching "End <keyword>" at the same nesting
    /// level; nested Sub/Function/If/For/Do/With/Select are tracked. Local
    /// `Dim`/`Const` declarations encountered while skipping are recorded as
    /// symbols (container = the enclosing procedure) so completion and hover
    /// can resolve them.
    fn skip_procedure_body(&mut self, container: &str) {
        self.depth += 1;
        if self.depth >= MAX_DEPTH {
            self.truncated = true;
            self.depth -= 1;
            return;
        }
        let mut block_depth = 1usize;
        while let Some(token) = self.peek() {
            if token.kind == TokenKind::Keyword {
                let folded = token.text.to_ascii_lowercase();
                if folded == "end" {
                    if let Some(next) = self.tokens.get(self.position + 1) {
                        let next_folded = next.text.to_ascii_lowercase();
                        if matches!(
                            next_folded.as_str(),
                            "sub" | "function" | "property" | "if" | "with" | "select"
                        ) {
                            block_depth -= 1;
                            if block_depth == 0 {
                                self.advance(); // end
                                self.advance(); // sub/function/...
                                self.depth -= 1;
                                return;
                            }
                        }
                    }
                } else if matches!(
                    folded.as_str(),
                    "sub" | "function" | "if" | "for" | "do" | "while" | "with" | "select"
                ) {
                    block_depth += 1;
                } else if folded == "dim" || folded == "const" {
                    // Local declaration: `Dim name As type` / `Const name = ...`.
                    // The name is the following identifier (or a keyword used
                    // as a name — VBA allows some; only identifiers are
                    // claimed here to avoid false symbols).
                    if let Some(next) = self
                        .tokens
                        .get(self.position + 1)
                        .filter(|next| next.kind == TokenKind::Identifier)
                    {
                        let name_token = next.clone();
                        self.symbols.push(Symbol {
                            name: name_token.text.clone(),
                            kind: if folded == "const" {
                                SymbolKind::Constant
                            } else {
                                SymbolKind::Variable
                            },
                            container: Some(container.to_string()),
                            start_line: name_token.start_line,
                            start_column: name_token.start_column,
                            end_line: name_token.end_line,
                            end_column: name_token.end_column,
                        });
                    }
                }
            }
            self.advance();
        }
        // Unterminated procedure: a recovery diagnostic at the last token.
        if let Some(token) = self.tokens.last() {
            self.error_at(token, "VBA0010", "Unterminated procedure body.");
        }
        self.depth -= 1;
    }

    fn parse_variable_or_constant(&mut self, folded: &str, _container: Option<&str>) {
        self.advance(); // dim/const
        let name_token = match self.peek() {
            Some(token)
                if token.kind == TokenKind::Identifier || token.kind == TokenKind::Keyword =>
            {
                token.clone()
            }
            other => {
                if let Some(token) = other {
                    self.error_at(token, "VBA0011", "Variable name expected.");
                }
                self.skip_to_statement_boundary();
                return;
            }
        };
        self.advance();
        let is_constant = folded == "const";
        let type_text = self.take_type_text();
        self.symbols.push(self.span_symbol(
            name_token.text.clone(),
            if is_constant {
                SymbolKind::Constant
            } else {
                SymbolKind::Variable
            },
            None,
            &name_token,
        ));
        self.members.push(ModuleMember::Variable {
            name: name_token.text.clone(),
            is_constant,
            type_text,
        });
    }

    /// Consume an optional `As type` clause text up to the statement boundary.
    fn take_type_text(&mut self) -> Option<String> {
        if let Some(token) = self.peek()
            && token.kind == TokenKind::Keyword
            && token.text_matches("as")
        {
            let mut text = String::from("As ");
            self.advance();
            while let Some(token) = self.peek() {
                if token.kind == TokenKind::Newline {
                    self.advance();
                    break;
                }
                text.push_str(&token.text);
                text.push(' ');
                self.advance();
            }
            return Some(text.trim_end().to_string());
        }
        self.skip_to_statement_boundary();
        None
    }

    fn parse_type_definition(&mut self) {
        self.advance(); // "type"
        let name_token = match self.peek() {
            Some(token) if token.kind == TokenKind::Identifier => token.clone(),
            other => {
                if let Some(token) = other {
                    self.error_at(token, "VBA0012", "Type name expected.");
                }
                self.skip_to_statement_boundary();
                return;
            }
        };
        self.advance();
        let mut member_count = 0usize;
        loop {
            match self.peek() {
                Some(token) if token.kind == TokenKind::Keyword && token.text_matches("end") => {
                    self.advance();
                    if let Some(next) = self.peek()
                        && next.kind == TokenKind::Keyword
                        && next.text_matches("type")
                    {
                        self.advance();
                    }
                    break;
                }
                Some(token) if token.kind == TokenKind::Newline => {
                    self.advance();
                }
                Some(token) if token.kind == TokenKind::Comment => {
                    self.advance();
                }
                Some(token)
                    if token.kind == TokenKind::Identifier || token.kind == TokenKind::Keyword =>
                {
                    let _ = self.take_statement_text();
                    member_count += 1;
                }
                Some(token) => {
                    self.error_at(token, "VBA0013", "Unexpected token inside Type block.");
                    self.advance();
                }
                None => {
                    self.error_at(&name_token, "VBA0014", "Unterminated Type block.");
                    break;
                }
            }
        }
        self.symbols.push(self.span_symbol(
            name_token.text.clone(),
            SymbolKind::Type,
            None,
            &name_token,
        ));
        self.members.push(ModuleMember::TypeDefinition {
            name: name_token.text.clone(),
            members: member_count,
        });
    }

    fn parse_enumeration(&mut self) {
        self.advance(); // "enum"
        let name_token = match self.peek() {
            Some(token) if token.kind == TokenKind::Identifier => token.clone(),
            other => {
                if let Some(token) = other {
                    self.error_at(token, "VBA0015", "Enum name expected.");
                }
                self.skip_to_statement_boundary();
                return;
            }
        };
        self.advance();
        let mut members = Vec::new();
        loop {
            match self.peek() {
                Some(token) if token.kind == TokenKind::Keyword && token.text_matches("end") => {
                    self.advance();
                    if let Some(next) = self.peek()
                        && next.kind == TokenKind::Keyword
                        && next.text_matches("enum")
                    {
                        self.advance();
                    }
                    break;
                }
                Some(token) if token.kind == TokenKind::Newline => {
                    self.advance();
                }
                Some(token) if token.kind == TokenKind::Comment => {
                    self.advance();
                }
                Some(token) if token.kind == TokenKind::Identifier => {
                    members.push(token.text.clone());
                    let member_token = token.clone();
                    let _ = self.take_statement_text();
                    self.symbols.push(self.span_symbol(
                        member_token.text.clone(),
                        SymbolKind::EnumMember,
                        Some(name_token.text.clone()),
                        &member_token,
                    ));
                }
                Some(token) => {
                    self.error_at(token, "VBA0016", "Unexpected token inside Enum block.");
                    self.advance();
                }
                None => {
                    self.error_at(&name_token, "VBA0017", "Unterminated Enum block.");
                    break;
                }
            }
        }
        self.symbols.push(self.span_symbol(
            name_token.text.clone(),
            SymbolKind::Enum,
            None,
            &name_token,
        ));
        self.members.push(ModuleMember::Enumeration {
            name: name_token.text.clone(),
            members,
        });
    }
}

/// Bounded diagnostic count per module.
const MAX_DIAGNOSTICS: usize = 200;
