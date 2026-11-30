//! Hand-written recursive-descent VBA parser with error recovery.
//!
//! Produces a serde-serializable AST and positioned diagnostics. Every parse
//! terminates: recursion depth is bounded, and error recovery always consumes
//! input (the recovery synchronizes at statement/declaration keywords and
//! newline tokens). Unsupported constructs are recorded — never as confirmed
//! semantic errors, since qualification of full VBA grammar coverage is out of
//! scope.
//!
//! Visibility versus lifetime: `Public`, `Private`, `Global` and `Friend` are
//! visibility modifiers; `Static` is a lifetime modifier (procedure storage or
//! static locals) and is never treated as visibility. Module-level `Static`
//! before a non-procedure declaration and `Friend`/`Global` outside their
//! applicable module types produce warnings, not hard errors.

use crate::lexer::{Token, TokenKind, lex};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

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

/// Declared visibility. `None` means "no modifier written" (VBA's implicit
/// default, which is Public in standard modules and Private elsewhere — the
/// resolver records what the source says, not a semantic inference).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Visibility {
    Public,
    Private,
    Global,
    Friend,
    #[default]
    None,
}

/// Standard module versus class module. Class modules are detected from the
/// `Attribute VB_GlobalNamespace` line that the VBA exporter writes for class
/// and form modules; everything else is a standard module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ModuleKind {
    #[default]
    Standard,
    Class,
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
    /// Declared type text when the parser saw an `As` clause (locals and
    /// parameters only; procedures carry `return_type_text` on the member).
    pub type_text: Option<String>,
}

/// One member inside a parsed module. Span fields are the declaration name's
/// token span plus the body range where applicable (1-based lines, 0-based
/// code-point columns from the lexer; the façade converts to UTF-16 columns).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ModuleMember {
    Procedure {
        name: String,
        is_function: bool,
        visibility: Visibility,
        is_static: bool,
        parameters: Vec<Parameter>,
        return_type_text: Option<String>,
        start_line: u32,
        end_line: u32,
        start_column: u32,
        end_column: u32,
    },
    Property {
        name: String,
        property_kind: PropertyKind,
        visibility: Visibility,
        parameters: Vec<Parameter>,
        return_type_text: Option<String>,
        start_line: u32,
        end_line: u32,
        start_column: u32,
        end_column: u32,
    },
    Variable {
        name: String,
        is_constant: bool,
        visibility: Visibility,
        is_static: bool,
        type_text: Option<String>,
        default_text: Option<String>,
        start_line: u32,
        start_column: u32,
        end_line: u32,
        end_column: u32,
    },
    TypeDefinition {
        name: String,
        visibility: Visibility,
        members: usize,
        start_line: u32,
        start_column: u32,
        end_line: u32,
        end_column: u32,
    },
    Enumeration {
        name: String,
        visibility: Visibility,
        members: Vec<String>,
        start_line: u32,
        start_column: u32,
        end_line: u32,
        end_column: u32,
    },
    OptionStatement {
        text: String,
    },
    Declare {
        name: String,
        visibility: Visibility,
        signature_text: String,
        start_line: u32,
        start_column: u32,
        end_line: u32,
        end_column: u32,
    },
    Event {
        name: String,
        visibility: Visibility,
        signature_text: String,
        start_line: u32,
        start_column: u32,
        end_line: u32,
        end_column: u32,
    },
    Unsupported {
        /// The statement keyword that was recognized but not modeled.
        text: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PropertyKind {
    Get,
    Let,
    Set,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct Parameter {
    pub name: String,
    pub is_optional: bool,
    /// True only when `ByVal` is written in the source.
    pub is_byval: bool,
    /// True only when `ByRef` is written in the source.
    pub is_byref: bool,
    pub is_param_array: bool,
    /// True when the declarator includes `()` / `(bounds)` after the name.
    pub is_array: bool,
    pub type_text: Option<String>,
    pub default_text: Option<String>,
}

/// A parsed module: attributes, options, members and the diagnostics
/// accumulated during recovery.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Module {
    pub attributes: Vec<String>,
    pub options: Vec<String>,
    pub members: Vec<ModuleMember>,
    pub diagnostics: Vec<Diagnostic>,
    pub symbols: Vec<Symbol>,
    /// True when the parser hit the recursion bound or an unrecoverable state.
    pub truncated: bool,
    pub module_kind: ModuleKind,
}

/// Modifiers gathered before a declaration keyword.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
struct Modifiers {
    visibility: Visibility,
    is_static: bool,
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
        module_kind: ModuleKind::Standard,
        name_claims: HashMap::new(),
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
    module_kind: ModuleKind,
    /// Module-level folded-name claims for duplicate detection. Property
    /// accessors of the same name under different kinds are legal and are
    /// counted separately (Get/Let/Set).
    name_claims: HashMap<String, NameClaims>,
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

    fn warning_at(&mut self, token: &Token, code: &str, message: &str) {
        if self.diagnostics.len() < MAX_DIAGNOSTICS {
            self.diagnostics.push(Diagnostic {
                severity: DiagnosticSeverity::Warning,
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
            type_text: None,
        }
    }

    fn parse_module(mut self) -> Module {
        // Class/form modules carry `Attribute VB_GlobalNamespace`; standard
        // modules never do. Scan once, deterministically.
        self.module_kind = if self.tokens.iter().any(|token| {
            token.kind == TokenKind::Identifier && token.text_matches("vb_globalnamespace")
        }) {
            ModuleKind::Class
        } else {
            ModuleKind::Standard
        };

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
                    if matches!(
                        token.text.to_ascii_lowercase().as_str(),
                        "private" | "public" | "global" | "static" | "friend"
                    ) =>
                {
                    self.parse_declaration(&token, Modifiers::default());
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
                    self.parse_declaration(&token, Modifiers::default());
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
            module_kind: self.module_kind,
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

    /// Validate visibility/lifetime combinations against the module kind.
    /// `Static` is only a lifetime modifier and only applies to procedures
    /// (as storage) and locals; `Friend` requires a class module; `Global`
    /// requires a standard module.
    fn check_modifiers(&mut self, keyword: &Token, modifiers: &Modifiers, is_procedure: bool) {
        if modifiers.is_static && !is_procedure {
            self.warning_at(
                keyword,
                "VBA0021",
                "Static is a lifetime modifier, not visibility, and does not apply to this declaration.",
            );
        }
        match modifiers.visibility {
            Visibility::Friend if self.module_kind != ModuleKind::Class => {
                self.warning_at(
                    keyword,
                    "VBA0021",
                    "Friend is only applicable in class or form modules.",
                );
            }
            Visibility::Global if self.module_kind == ModuleKind::Class => {
                self.warning_at(
                    keyword,
                    "VBA0021",
                    "Global is only applicable in standard modules.",
                );
            }
            _ => {}
        }
    }

    fn parse_declaration(&mut self, keyword: &Token, mut modifiers: Modifiers) {
        if self.depth >= MAX_DEPTH {
            self.truncated = true;
            return;
        }
        let folded = keyword.text.to_ascii_lowercase();
        // Modifier keywords: accumulate and re-dispatch on the next
        // declaration keyword. `Static` is a lifetime modifier here; only
        // procedure declarations may carry it at module level.
        if matches!(
            folded.as_str(),
            "private" | "public" | "global" | "static" | "friend"
        ) {
            self.advance();
            match folded.as_str() {
                "private" => modifiers.visibility = Visibility::Private,
                "public" => modifiers.visibility = Visibility::Public,
                "global" => modifiers.visibility = Visibility::Global,
                "friend" => modifiers.visibility = Visibility::Friend,
                _ => modifiers.is_static = true,
            }
            let next = match self.peek() {
                Some(next) => next.clone(),
                None => {
                    self.error_at(
                        keyword,
                        "VBA0003",
                        "Visibility keyword without a declaration.",
                    );
                    return;
                }
            };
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
                        | "private"
                        | "public"
                        | "global"
                        | "static"
                        | "friend"
                )
            {
                self.parse_declaration(&next, modifiers);
                return;
            }
            // VBA module variables need no `Dim` after a visibility keyword:
            // `Public x As Long`, `Private y`, `Global z As Collection`.
            // `Static`/`Friend` cannot prefix a bare declarator.
            if next.kind == TokenKind::Identifier
                && !modifiers.is_static
                && matches!(
                    modifiers.visibility,
                    Visibility::Public | Visibility::Private | Visibility::Global
                )
            {
                self.check_modifiers(keyword, &modifiers, false);
                self.parse_variable_or_constant("dim", modifiers, false);
                return;
            }
            self.error_at(
                keyword,
                "VBA0003",
                "Visibility keyword without a declaration.",
            );
            self.skip_to_statement_boundary();
            return;
        }

        match folded.as_str() {
            "sub" | "function" => {
                self.check_modifiers(keyword, &modifiers, true);
                self.parse_procedure(&folded, modifiers);
            }
            "property" => {
                self.check_modifiers(keyword, &modifiers, true);
                self.parse_property(modifiers);
            }
            "const" | "dim" => {
                self.check_modifiers(keyword, &modifiers, false);
                self.parse_variable_or_constant(&folded, modifiers, true);
            }
            "type" => {
                self.check_modifiers(keyword, &modifiers, false);
                self.parse_type_definition(modifiers);
            }
            "enum" => {
                self.check_modifiers(keyword, &modifiers, false);
                self.parse_enumeration(modifiers);
            }
            "declare" => {
                self.check_modifiers(keyword, &modifiers, false);
                self.parse_declare(modifiers);
            }
            "event" => {
                self.check_modifiers(keyword, &modifiers, false);
                self.parse_event(modifiers);
            }
            _ => {
                self.error_at(keyword, "VBA0004", "Unhandled declaration keyword.");
                self.skip_to_statement_boundary();
            }
        }
    }

    /// A duplicate module-level declaration: the second occurrence gets a
    /// warning. Property accessors of the same name under different kinds
    /// (Get/Let/Set) are legal and never duplicates; every other combination
    /// (procedure/procedure, value/value, procedure/value, or a name shared
    /// with an accessor) collides in VBA ("Ambiguous name detected").
    fn claim_name(
        &mut self,
        name_token: &Token,
        bucket: NameBucket,
        property_kind: Option<PropertyKind>,
    ) {
        let folded = name_token.text.to_ascii_lowercase();
        let claims = self.name_claims.entry(folded).or_default();
        let duplicate = match bucket {
            NameBucket::Procedure => {
                let duplicate = claims.procedures >= 1
                    || claims.values >= 1
                    || claims.accessors_get >= 1
                    || claims.accessors_let >= 1
                    || claims.accessors_set >= 1;
                claims.procedures += 1;
                duplicate
            }
            NameBucket::Value => {
                let duplicate = claims.values >= 1
                    || claims.procedures >= 1
                    || claims.accessors_get >= 1
                    || claims.accessors_let >= 1
                    || claims.accessors_set >= 1;
                claims.values += 1;
                duplicate
            }
            NameBucket::Accessor => {
                let same_kind = match property_kind {
                    Some(PropertyKind::Get) => claims.accessors_get >= 1,
                    Some(PropertyKind::Let) => claims.accessors_let >= 1,
                    Some(PropertyKind::Set) => claims.accessors_set >= 1,
                    None => claims.accessors_get >= 1,
                };
                let cross = claims.procedures >= 1 || claims.values >= 1;
                match property_kind {
                    Some(PropertyKind::Get) => claims.accessors_get += 1,
                    Some(PropertyKind::Let) => claims.accessors_let += 1,
                    Some(PropertyKind::Set) => claims.accessors_set += 1,
                    None => claims.accessors_get += 1,
                }
                same_kind || cross
            }
        };
        if duplicate {
            self.warning_at(
                name_token,
                "VBA0020",
                "Duplicate declaration in module scope; references may be ambiguous.",
            );
        }
    }

    fn parse_procedure(&mut self, folded: &str, modifiers: Modifiers) {
        // "sub"/"function" keyword.
        self.advance();
        let name_token = match self.peek() {
            Some(token)
                if token.kind == TokenKind::Identifier
                    || (token.kind == TokenKind::Keyword && !token.text_matches("as")) =>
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
        let return_type_text = self.take_return_type_text();
        let mut seen = parameter_name_set(&parameters);
        let end = self.skip_procedure_body(&name_token.text, &mut seen);
        let (start_line, end_line) = (
            name_token.start_line,
            end.unwrap_or_else(|| self.last_line()),
        );
        let symbol_kind = if is_function {
            SymbolKind::Function
        } else {
            SymbolKind::Procedure
        };
        self.symbols.push(self.span_symbol(
            name_token.text.clone(),
            symbol_kind,
            Some(String::from("(module)")),
            &name_token,
        ));
        self.members.push(ModuleMember::Procedure {
            name: name_token.text.clone(),
            is_function,
            visibility: modifiers.visibility,
            is_static: modifiers.is_static,
            parameters,
            return_type_text,
            start_line,
            end_line,
            start_column: name_token.start_column,
            end_column: name_token.end_column,
        });
        self.claim_name(&name_token, NameBucket::Procedure, None);
    }

    fn parse_property(&mut self, modifiers: Modifiers) {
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
                if token.kind == TokenKind::Identifier
                    || (token.kind == TokenKind::Keyword && !token.text_matches("as")) =>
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
        let return_type_text = self.take_return_type_text();
        let mut seen = parameter_name_set(&parameters);
        let end = self.skip_procedure_body(&name_token.text, &mut seen);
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
            visibility: modifiers.visibility,
            parameters,
            return_type_text,
            start_line: name_token.start_line,
            end_line: end.unwrap_or_else(|| self.last_line()),
            start_column: name_token.start_column,
            end_column: name_token.end_column,
        });
        self.claim_name(&name_token, NameBucket::Accessor, Some(property_kind));
    }

    /// Parse the parameter list, preserving ByVal/ByRef/Optional/ParamArray,
    /// array declarators, types and default values. Recovers on mismatch and
    /// always terminates.
    fn parse_parameter_list(&mut self) -> Vec<Parameter> {
        let mut parameters = Vec::new();
        let open = match self.peek() {
            Some(token) if token.kind == TokenKind::Separator && token.text == "(" => token.clone(),
            _ => return parameters,
        };
        self.advance();
        loop {
            let token = match self.peek() {
                Some(token) => token.clone(),
                None => {
                    self.error_at(&open, "VBA0009", "Unterminated parameter list.");
                    break;
                }
            };
            if token.kind == TokenKind::Separator && token.text == ")" {
                self.advance();
                break;
            }
            // Modifier prefixes.
            if token.kind == TokenKind::Keyword
                && matches!(
                    token.text.to_ascii_lowercase().as_str(),
                    "optional" | "byval" | "byref" | "paramarray"
                )
            {
                self.advance();
                continue;
            }
            if token.kind == TokenKind::Separator && token.text == "," {
                self.advance();
                continue;
            }
            if token.kind == TokenKind::Newline {
                self.error_at(&open, "VBA0009", "Unterminated parameter list.");
                break;
            }
            // Parameter name (identifiers only; keywords used as names are
            // rejected except where VBA itself allows them, to avoid eating
            // the As clause).
            if token.kind != TokenKind::Identifier {
                self.error_at(&token, "VBA0008", "Parameter expected.");
                self.advance();
                continue;
            }
            let name_token = token.clone();
            self.advance();
            // Look back at the consumed prefix tokens to classify this
            // parameter (Optional/ByVal/ByRef/ParamArray directly before it).
            // The walk starts past the name token itself.
            let mut is_optional = false;
            let mut is_byval = false;
            let mut is_byref = false;
            let mut is_param_array = false;
            let mut back = self.position.saturating_sub(1); // at the name
            while back > 0 {
                back -= 1;
                let previous = &self.tokens[back];
                match previous.kind {
                    TokenKind::Keyword => {
                        let text = previous.text.to_ascii_lowercase();
                        match text.as_str() {
                            "optional" => is_optional = true,
                            "byval" => is_byval = true,
                            "byref" => is_byref = true,
                            "paramarray" => is_param_array = true,
                            _ => break,
                        }
                    }
                    TokenKind::Separator if previous.text == "," || previous.text == "(" => break,
                    _ => break,
                }
            }
            // Array declarator: `name()` or `name(0 To 4)`.
            let mut is_array = false;
            if let Some(next) = self.peek()
                && next.kind == TokenKind::Separator
                && next.text == "("
            {
                self.advance();
                let mut depth = 1usize;
                while let Some(inner) = self.peek() {
                    let inner = inner.clone();
                    if inner.kind == TokenKind::Separator && inner.text == "(" {
                        depth += 1;
                    }
                    if inner.kind == TokenKind::Separator && inner.text == ")" {
                        depth -= 1;
                        self.advance();
                        if depth == 0 {
                            break;
                        }
                        continue;
                    }
                    if inner.kind == TokenKind::Newline {
                        break;
                    }
                    self.advance();
                }
                is_array = true;
            }
            // Optional type clause.
            let mut type_text = None;
            if let Some(next) = self.peek()
                && next.kind == TokenKind::Keyword
                && next.text_matches("as")
            {
                self.advance();
                type_text = Some(self.take_type_text_until_delimiter());
            }
            // Optional default value.
            let mut default_text = None;
            if let Some(next) = self.peek()
                && next.kind == TokenKind::Operator
                && next.text == "="
            {
                self.advance();
                default_text = Some(self.take_type_text_until_delimiter());
            }
            if is_param_array && !is_array {
                // ParamArray names are always array-like.
                is_array = true;
            }
            let duplicate = parameters
                .iter()
                .any(|existing| existing.name.eq_ignore_ascii_case(&name_token.text));
            if duplicate {
                self.warning_at(
                    &name_token,
                    "VBA0020",
                    "Duplicate parameter name; references may be ambiguous.",
                );
            }
            parameters.push(Parameter {
                name: name_token.text.clone(),
                is_optional,
                is_byval,
                is_byref,
                is_param_array,
                is_array,
                type_text: type_text.clone(),
                default_text,
            });
            self.symbols.push(Symbol {
                name: name_token.text.clone(),
                kind: SymbolKind::Parameter,
                container: None,
                start_line: name_token.start_line,
                start_column: name_token.start_column,
                end_line: name_token.end_line,
                end_column: name_token.end_column,
                type_text: type_text.clone(),
            });
        }
        parameters
    }

    /// Capture the return type after a closing parameter list, e.g.
    /// `Function Name() As String * 10`. Consumes the tokens.
    fn take_return_type_text(&mut self) -> Option<String> {
        if let Some(token) = self.peek()
            && token.kind == TokenKind::Keyword
            && token.text_matches("as")
        {
            self.advance();
            let text = self.take_type_text_until_delimiter();
            return Some(text);
        }
        None
    }

    /// Take type/default-value tokens until a depth-0 `,`, `)` or newline,
    /// leaving the delimiter unconsumed. Joins token text with spaces except
    /// around member-access dots. A depth-0 `=` also terminates (it separates
    /// an optional-parameter type from its default value).
    fn take_type_text_until_delimiter(&mut self) -> String {
        let mut text = String::new();
        let mut depth = 0usize;
        while let Some(token) = self.peek() {
            let token = token.clone();
            if token.kind == TokenKind::Newline {
                break;
            }
            if token.kind == TokenKind::Separator {
                if token.text == "," && depth == 0 {
                    break;
                }
                if token.text == ")" && depth == 0 {
                    break;
                }
                if token.text == "(" {
                    depth += 1;
                }
                if token.text == ")" {
                    depth = depth.saturating_sub(1);
                }
            }
            if token.kind == TokenKind::Operator && token.text == "=" && depth == 0 {
                break;
            }
            if !text.is_empty() && token.text != "." {
                text.push(' ');
            }
            text.push_str(&token.text);
            self.advance();
        }
        text
    }

    /// Skip tokens until the matching "End <keyword>" at the same nesting
    /// level; nested Sub/Function/If/For/Do/While/With/Select are tracked.
    /// Local `Dim`/`Const`/`Static` declarations encountered while skipping
    /// are recorded as symbols (container = the enclosing procedure) so
    /// completion and hover can resolve them, with duplicate detection in the
    /// `seen` set. Returns the line of the terminating `End` token.
    fn skip_procedure_body(
        &mut self,
        container: &str,
        seen: &mut std::collections::HashSet<String>,
    ) -> Option<u32> {
        self.depth += 1;
        if self.depth >= MAX_DEPTH {
            self.truncated = true;
            self.depth -= 1;
            return None;
        }
        let mut block_depth = 1usize;
        let mut end_line = None;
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
                                end_line = Some(token.start_line);
                                self.advance(); // end
                                self.advance(); // sub/function/...
                                self.depth -= 1;
                                return end_line;
                            }
                        }
                    }
                } else if matches!(
                    folded.as_str(),
                    "sub" | "function" | "if" | "for" | "do" | "while" | "with" | "select"
                ) {
                    block_depth += 1;
                } else if folded == "dim" || folded == "const" || folded == "static" {
                    // Local declaration: `Dim name As type` / `Const name = ...`
                    // / `Static name As ...`. Only identifiers are claimed to
                    // avoid false symbols.
                    if let Some(next) = self.tokens.get(self.position + 1)
                        && next.kind == TokenKind::Identifier
                    {
                        let name_token = next.clone();
                        let folded_name = name_token.text.to_ascii_lowercase();
                        let duplicate = !seen.insert(folded_name);
                        if duplicate {
                            self.warning_at(
                                &name_token,
                                "VBA0020",
                                "Duplicate declaration in procedure scope.",
                            );
                        }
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
                            type_text: self.local_type_text(self.position + 1),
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
        end_line
    }

    fn last_line(&self) -> u32 {
        self.tokens.last().map(|token| token.end_line).unwrap_or(1)
    }

    /// Read-only capture of an `As type` clause following a local declaration
    /// whose name token sits at `name_position`. Never consumes input.
    fn local_type_text(&self, name_position: usize) -> Option<String> {
        let after_name = self.tokens.get(name_position + 1)?;
        if !(after_name.kind == TokenKind::Keyword && after_name.text_matches("as")) {
            return None;
        }
        let mut text = String::new();
        let mut depth = 0usize;
        let mut index = name_position + 2;
        while let Some(token) = self.tokens.get(index) {
            if token.kind == TokenKind::Newline {
                break;
            }
            if token.kind == TokenKind::Separator {
                if token.text == "," && depth == 0 {
                    break;
                }
                if token.text == "(" {
                    depth += 1;
                }
                if token.text == ")" {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
            }
            if !text.is_empty() && token.text != "." {
                text.push(' ');
            }
            text.push_str(&token.text);
            index += 1;
        }
        Some(text)
    }

    /// Module-level `Dim`/`Const` with multiple declarators
    /// (`Dim a, b As Long` — the type attaches only to the declarator it
    /// follows, matching VBA semantics). `consume_keyword` is false when the
    /// declaration was reached through a visibility keyword with no `Dim`.
    fn parse_variable_or_constant(
        &mut self,
        folded: &str,
        modifiers: Modifiers,
        consume_keyword: bool,
    ) {
        if consume_keyword {
            self.advance(); // dim/const
        }
        let is_constant = folded == "const";
        loop {
            let name_token = match self.peek() {
                Some(token)
                    if token.kind == TokenKind::Identifier
                        || (token.kind == TokenKind::Keyword && !token.text_matches("as")) =>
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
            // Optional array declarator.
            let mut type_text = None;
            if let Some(next) = self.peek()
                && next.kind == TokenKind::Separator
                && next.text == "("
            {
                self.advance();
                let mut depth = 1usize;
                while let Some(inner) = self.peek() {
                    let inner = inner.clone();
                    if inner.kind == TokenKind::Separator && inner.text == "(" {
                        depth += 1;
                    }
                    if inner.kind == TokenKind::Separator && inner.text == ")" {
                        depth -= 1;
                        self.advance();
                        if depth == 0 {
                            break;
                        }
                        continue;
                    }
                    if inner.kind == TokenKind::Newline {
                        break;
                    }
                    self.advance();
                }
            }
            if let Some(next) = self.peek()
                && next.kind == TokenKind::Keyword
                && next.text_matches("as")
            {
                self.advance();
                type_text = Some(self.take_type_text_until_delimiter());
            }
            // Const values: `Const x As Long = 5` — capture the initializer.
            let mut default_text = None;
            if is_constant
                && let Some(next) = self.peek()
                && next.kind == TokenKind::Operator
                && next.text == "="
            {
                self.advance();
                default_text = Some(self.take_type_text_until_delimiter());
            }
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
                visibility: modifiers.visibility,
                is_static: false,
                type_text,
                default_text,
                start_line: name_token.start_line,
                start_column: name_token.start_column,
                end_line: name_token.end_line,
                end_column: name_token.end_column,
            });
            self.claim_name(&name_token, NameBucket::Value, None);
            match self.peek() {
                Some(token) if token.kind == TokenKind::Separator && token.text == "," => {
                    self.advance();
                }
                Some(token) if token.kind == TokenKind::Newline => {
                    self.advance();
                    return;
                }
                Some(token) => {
                    self.error_at(token, "VBA0011", "Variable list separator expected.");
                    self.skip_to_statement_boundary();
                    return;
                }
                None => return,
            }
        }
    }

    fn parse_type_definition(&mut self, modifiers: Modifiers) {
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
        let mut end_span = None;
        loop {
            match self.peek() {
                Some(token) if token.kind == TokenKind::Keyword && token.text_matches("end") => {
                    end_span = Some(token.clone());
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
        let (end_line, end_column) = end_span
            .map(|token| (token.end_line, token.end_column))
            .unwrap_or((self.last_line(), name_token.end_column));
        self.symbols.push(self.span_symbol(
            name_token.text.clone(),
            SymbolKind::Type,
            None,
            &name_token,
        ));
        self.members.push(ModuleMember::TypeDefinition {
            name: name_token.text.clone(),
            visibility: modifiers.visibility,
            members: member_count,
            start_line: name_token.start_line,
            start_column: name_token.start_column,
            end_line,
            end_column,
        });
        self.claim_name(&name_token, NameBucket::Value, None);
    }

    fn parse_enumeration(&mut self, modifiers: Modifiers) {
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
        let mut end_span = None;
        loop {
            match self.peek() {
                Some(token) if token.kind == TokenKind::Keyword && token.text_matches("end") => {
                    end_span = Some(token.clone());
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
                    let folded_member = token.text.to_ascii_lowercase();
                    if members
                        .iter()
                        .any(|existing: &String| existing.to_ascii_lowercase() == folded_member)
                    {
                        self.warning_at(
                            token,
                            "VBA0020",
                            "Duplicate enum member; references may be ambiguous.",
                        );
                    }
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
        let (end_line, end_column) = end_span
            .map(|token| (token.end_line, token.end_column))
            .unwrap_or((self.last_line(), name_token.end_column));
        self.symbols.push(self.span_symbol(
            name_token.text.clone(),
            SymbolKind::Enum,
            None,
            &name_token,
        ));
        self.members.push(ModuleMember::Enumeration {
            name: name_token.text.clone(),
            visibility: modifiers.visibility,
            members,
            start_line: name_token.start_line,
            start_column: name_token.start_column,
            end_line,
            end_column,
        });
        self.claim_name(&name_token, NameBucket::Value, None);
    }

    /// `Declare [PtrSafe] {Sub|Function} name Lib "..." ...`
    fn parse_declare(&mut self, modifiers: Modifiers) {
        self.advance(); // "declare"
        // Optional PtrSafe.
        if let Some(token) = self.peek()
            && token.kind == TokenKind::Identifier
            && token.text_matches("ptrsafe")
        {
            self.advance();
        }
        let kind_text = match self.peek() {
            Some(token)
                if token.kind == TokenKind::Keyword
                    && (token.text_matches("sub") || token.text_matches("function")) =>
            {
                let text = token.text.clone();
                self.advance();
                text
            }
            _ => String::from("Function"),
        };
        let name_token = match self.peek() {
            Some(token)
                if token.kind == TokenKind::Identifier
                    || (token.kind == TokenKind::Keyword
                        && !(token.text_matches("sub")
                            || token.text_matches("function")
                            || token.text_matches("lib"))) =>
            {
                token.clone()
            }
            other => {
                if let Some(token) = other {
                    self.error_at(token, "VBA0005", "Declared procedure name expected.");
                }
                self.skip_to_statement_boundary();
                return;
            }
        };
        self.advance();
        let signature_text = self.take_statement_text();
        let name = name_token.text.clone();
        self.members.push(ModuleMember::Declare {
            name: name.clone(),
            visibility: modifiers.visibility,
            signature_text: format!("{kind_text} {name} {signature_text}")
                .trim_end()
                .to_string(),
            start_line: name_token.start_line,
            start_column: name_token.start_column,
            end_line: name_token.end_line,
            end_column: name_token.end_column,
        });
        self.symbols
            .push(self.span_symbol(name, SymbolKind::Function, None, &name_token));
        self.claim_name(&name_token, NameBucket::Procedure, None);
    }

    fn parse_event(&mut self, modifiers: Modifiers) {
        self.advance(); // "event"
        let name_token = match self.peek() {
            Some(token)
                if token.kind == TokenKind::Identifier
                    || (token.kind == TokenKind::Keyword && !token.text_matches("as")) =>
            {
                token.clone()
            }
            other => {
                if let Some(token) = other {
                    self.error_at(token, "VBA0007", "Event name expected.");
                }
                self.skip_to_statement_boundary();
                return;
            }
        };
        self.advance();
        let signature_text = self.take_statement_text();
        let name = name_token.text.clone();
        self.members.push(ModuleMember::Event {
            name: name.clone(),
            visibility: modifiers.visibility,
            signature_text: format!("{name} {signature_text}").trim_end().to_string(),
            start_line: name_token.start_line,
            start_column: name_token.start_column,
            end_line: name_token.end_line,
            end_column: name_token.end_column,
        });
        self.symbols
            .push(self.span_symbol(name, SymbolKind::Event, None, &name_token));
        self.claim_name(&name_token, NameBucket::Value, None);
    }
}

/// Buckets for module-level duplicate detection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NameBucket {
    Procedure,
    Value,
    Accessor,
}

/// Per-name claim counts across the module-level buckets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct NameClaims {
    procedures: usize,
    values: usize,
    accessors_get: usize,
    accessors_let: usize,
    accessors_set: usize,
}

/// Folded parameter names for local duplicate detection.
fn parameter_name_set(parameters: &[Parameter]) -> std::collections::HashSet<String> {
    parameters
        .iter()
        .map(|parameter| parameter.name.to_ascii_lowercase())
        .collect()
}

/// Bounded diagnostic count per module.
const MAX_DIAGNOSTICS: usize = 200;

/// Parse source text directly (lex + parse convenience for callers that have
/// the raw text).
pub fn parse_source(source: &str) -> Module {
    parse(&lex(source))
}
