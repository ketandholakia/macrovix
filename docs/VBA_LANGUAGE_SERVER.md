# MacroVix — Vba Language Server

Status: proposed baseline v0.1; native capabilities require qualification.

Implement lexer/parser, AST, scopes, symbols, type resolution and LSP transport. Preserve source spans and conditional compilation; support modules, classes, properties, attributes, line continuations, events and default members. Incremental document versions; cancel stale analysis. Completion and hover use selected typelib metadata; unknown members are warnings when late-bound. Rename must not alter strings/comments or unresolved references. Test corpus includes malformed syntax, legacy encodings and cross-module references. Do not implement a VBA runtime or claim full compiler equivalence.
