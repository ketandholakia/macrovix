//! VBA language crate: deterministic lexer, parser and AST for the MacroVix
//! language service. Pure computation over text — no Tauri, no COM, no
//! filesystem access, no VBA execution. Untrusted source is analysis input.

pub mod lexer;
pub mod parser;

pub use lexer::{Token, TokenKind, lex, lexical_errors};
pub use parser::{Diagnostic, DiagnosticSeverity, Module, Symbol, SymbolKind, parse};

#[cfg(test)]
mod parser_tests;
