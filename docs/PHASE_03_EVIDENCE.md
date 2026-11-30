# Phase 3 — Language tools planning evidence

**2026-11-30:** Phase 2 closed ([ADR-036](adr/ADR-036.md)); **Phase 3 planning
authorized** with review gates (incremental permission diff, dependency
approvals, derived metadata content, implementation authorization). No
Phase 3 dependencies installed; no CorelDRAW activation.

| Evidence | Actual result |
|---|---|
| Authoritative scope review | `prompts/phase-03.md` (VBA parser/LSP, metadata, inspector, Git, tests; acceptance = version-aware diagnostics and completion) reconciled against [VBA_LANGUAGE_SERVER](VBA_LANGUAGE_SERVER.md), [ARCHITECTURE](ARCHITECTURE.md), [COREL_BRIDGE_SPEC](COREL_BRIDGE_SPEC.md), [PROJECT_FORMAT](PROJECT_FORMAT.md), [SECURITY_MODEL](SECURITY_MODEL.md), [TEST_STRATEGY](TEST_STRATEGY.md), [ADR-036](adr/ADR-036.md) and the implemented Phase 2 workbench source. API browser placeholder and native macro/C# run remain qualification-gated per the Phase 2 plan. |
| Parser dependency decision | Hand-written recursive-descent lexer/parser proposed (no external parser dependency): keeps the AST serde-serializable for the cross-language fixture harness, avoids parser-generator licensing/build complexity, and satisfies the bounded-resource requirements. Exact alternative evaluations recorded in the plan; nothing installed. |
| Git dependency decision | Two options recorded: (a) invoke the installed `git` executable with fixed argument vectors and no credential handling; (b) link a library (`git2`). Option (a) preferred for supply-chain simplicity; exact versions presented at implementation review before any dependency is added. |
| Language-service boundary | In-process Tokio worker inside the existing broker (analysis is pure computation; crash isolation via `spawn_blocking` + panic-catching with the Phase 1 `restart()` restart pattern). No LSP server/JSON-RPC stack needed for the single-client IDE; an external LSP process remains an option if a future phase requires external tooling. |
| Version semantics | Disk identity = Phase 2 `mvxrev-` revision tokens (unchanged). Editor buffers carry a separate monotonic `bufferVersion` so stale analysis results cannot overwrite newer diagnostics; tested in T3-07. |
| Metadata provenance | Static API metadata derived from the Phase 0 recorded type-library extraction, compiled in as versioned data files (23.5.0.506 first), rendered with explicit provenance; unknown versions fall back to the nearest qualified baseline with a marker; no proprietary binaries redistributed; no live CorelDRAW required. |
| Planning deliverables | [PHASE_03_PLAN.md](PHASE_03_PLAN.md), [PHASE_03_CHECKLIST.md](PHASE_03_CHECKLIST.md), this log. Phase 3 marked PLANNING in the roadmap; implementation awaits authorization. |

## Implementation evidence

**2026-12-01:** T3-01..T3-04 implemented on the Phase 2 baseline (commits
`0e6cfa6`, `362d85f`). No new runtime dependencies (lexer/parser: `serde` and
`serde_json` only); no LSP process; no VBA execution during analysis; no
CorelDRAW activation or metadata publication; no permission changes.

| Slice | Actual result |
|---|---|
| T3-01 contracts | `contracts/language.schema.json` (19 defs; `SymbolKind` extended with `event`), `tools/codegen/language.mjs` emitting `LanguageProtocol`/`LanguageTypes`/`LANGUAGE_*` identifiers, `pnpm generate:language` wired into `pnpm lint`. Generated TS/Rust/C# outputs committed; contract shapes match the language spec (1-based lines, 0-based UTF-16 columns). |
| T3-02 lexer | `crates/vba-language/src/lexer.rs`: deterministic hand-written lexer — keywords (case-insensitive), identifiers, numeric literals (decimal/hex/octal/floats, type suffixes `$ % & ! @ #`), strings with doubled-quote escapes, `'` and `REM` comments, `:` separators, `_` line continuations, conditional-compilation tokens, `Attribute` tokens, error tokens with spans; guaranteed forward progress. 10 unit tests in-crate. |
| T3-03 parser | `crates/vba-language/src/parser.rs`: recursive-descent parser with recovery (statement-boundary synchronization), serializable serde AST (`Module`/`ModuleMember`/`Symbol`), bounded diagnostics (≤ 200), bounded recursion (depth 64), `truncated` flag; local `Dim`/`Const` declarations collected with their enclosing procedure as container. 12 unit tests (`parser_tests.rs`); crate total 22 passed, 0 failed (`cargo test --locked -p macrovix-vba-language`). |
| T3-04 façade | `crates/workbench/src/language.rs`: size validation (2 MiB cap, refused before parsing), buffer-version tagging on every result, bounded diagnostics/symbols/completions (200/400/100) with truncation reported, UTF-16 word extraction, no filesystem access, stateless per request. 6 unit tests (`cargo test --locked -p macrovix-workbench --lib language`). |
| Contract plumbing | `macrovix_protocol::language` namespace added in `crates/protocol/src/lib.rs` (language-specific `DocumentKey`/`RelativePath` bounds stay distinct from the Phase 2 workbench types). `Language.Generated.cs` regenerated with `event` symbol kind. |
| Gates at slice close | `cargo clippy --locked --workspace --all-targets -- -D warnings` exit 0; `cargo test --locked` protocol 5 / vba-language 22 / workbench 58 (incl. 6 language) passed; `pnpm lint`, `pnpm typecheck`, `pnpm test` exit 0 (studio 22/22, protocol suite fail 0); `Test-Phase01Contracts.ps1` PASS; `dotnet build native/MacroVix.sln -warnaserror` exit 0; `dotnet run --project native/tests/MacroVix.Protocol.Tests` PASS (protocol/bridge/workbench fixtures). |
| Pending | Full `scripts/verify.ps1` + clean-checkout verification running at slice close; results recorded below when complete. |
