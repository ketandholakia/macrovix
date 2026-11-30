//! VBA language crate: deterministic lexer, parser, resolution and signatures
//! for the MacroVix language service. Pure computation over text — no Tauri,
//! no COM, no filesystem access, no VBA execution. Untrusted source is
//! analysis input.

pub mod lexer;
pub mod parser;
pub mod resolution;
pub mod signatures;

pub use lexer::{Token, TokenKind, lex, lexical_errors};
pub use parser::{
    Diagnostic, DiagnosticSeverity, Module, ModuleKind, ModuleMember, Parameter, PropertyKind,
    Symbol, SymbolKind, Visibility, parse, parse_source,
};
pub use resolution::{Resolution, ResolvedSymbol, display_label, parameter_label, resolve_at};
pub use signatures::{SignatureContext, signature_context};

#[cfg(test)]
mod parser_tests;
