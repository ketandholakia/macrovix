# Phase 3 — Language tools implementation plan

Status: **IN PROGRESS** (T3-01..T3-10 accepted; T3-09 production extraction,
strict-loader, real-window and full verification gates passed. T3-11 has an
unregistered offline Git inspection prototype; T3-11/T3-12 activation gates
remain separate. T3-14 clean-checkout verification is pending). Production
metadata remains local-only.
Authoritative scope: [the Phase 3 prompt](../prompts/phase-03.md)
(VBA parser/LSP, metadata, inspector, Git, tests; acceptance = version-aware
diagnostics and completion) reconciled against [PROJECT_FORMAT](PROJECT_FORMAT.md),
[ARCHITECTURE](ARCHITECTURE.md), [VBA_LANGUAGE_SERVER](VBA_LANGUAGE_SERVER.md),
[COREL_BRIDGE_SPEC](COREL_BRIDGE_SPEC.md), [SECURITY_MODEL](SECURITY_MODEL.md),
[TEST_STRATEGY](TEST_STRATEGY.md), [ADR-036](adr/ADR-036.md) and the
implemented Phase 2 source.

## Objective

Build MacroVix language intelligence and developer productivity on the
verified Phase 2 IDE: a VBA lexer/parser with error recovery feeding
diagnostics, symbol indexing and navigation (completion, hover, signature
help, go-to-definition, references, rename analysis), version-aware
CorelDRAW API metadata with an API browser and object inspector, and
workspace Git status integration — all through typed, contained, authorized
boundaries.

Hard distinctions maintained throughout:

- **Syntax highlighting (Phase 2, done) vs semantic language intelligence
  (Phase 3)**: the Monarch tokenizer is cosmetic; Phase 3 adds a real parse.
- **Static analysis vs native runtime inspection**: static metadata and
  recorded type-library evidence never claim live COM state; macro execution
  stays unsupported until qualification ([ADR-031](adr/ADR-031.md)).
- **Disk revision tokens vs editor-buffer versions**: `mvxrev-` tokens
  identify on-disk content (Phase 2); language services additionally carry a
  monotonically increasing per-document buffer version so stale analysis
  results can never overwrite newer diagnostics.

## Architecture

```mermaid
flowchart TD
    UI[React workbench / Monaco providers] --> RS[Tauri Rust services]
    RS --> DB[SQLite + filesystem]
    RS --> LS[VBA language service worker]
    RS --> IDX[Workspace indexer worker]
    RS --> META[API metadata store read-only]
    RS --> GIT[Git plumbing adapter]
    LS --> AST[Typed AST + diagnostics]
    IDX --> SYM[Symbol tables per workspace]
    META --> VER[Version-selected CorelDRAW metadata]
```

- **Ownership**: the parser/lexer and AST live in a new
  `crates/vba-language` (pure Rust, no Tauri/COM dependencies) — deterministic,
  unit-testable, reusable by the indexer and the service layer. The language
  service runs as a **separate Tokio worker task inside the existing broker
  process** (not an external process): analysis is pure computation over text,
  so crash isolation is provided by `spawn_blocking` + panic-catching rather
  than process boundaries; a panic marks the service degraded and restarts the
  worker (Phase 1 `restart()` pattern).
- **No duplicate document models**: the workbench remains the single owner of
  editor content; analysis requests carry `(documentKey, bufferVersion, text)`
  and results are tagged with that version. Diagnostics for a document are
  applied only if the reported buffer version equals the current one.
- **Incremental analysis**: per-document parse trees are rebuilt from scratch
  on change (VBA files are small — bounded at the resource limits below) but
  symbol resolution and workspace indexing are cached per revision token and
  invalidated by file events.
- **Debounce + cancellation**: analysis is debounced (300 ms idle); in-flight
  requests carry a cancellation token checked between parse phases.
- **Monaco integration**: diagnostics via `monaco.editor.setModelMarkers`,
  completion/hover/signature/definition/references via `register*Provider`,
  all backed by typed invoke calls into the Rust services; providers return
  promises that reject on cancellation (Monaco surfaces them harmlessly).

## Proposed crate/service structure

| Unit | Purpose |
|---|---|
| `crates/vba-language` | Lexer, parser, AST, symbol extraction, diagnostics — pure functions over text |
| `crates/vba-language/src/diagnostics.rs` | Bounded, versioned diagnostic production with error recovery |
| `crates/workbench/src/language.rs` | Service façade: request routing, version gating, cancellation, caches |
| `crates/workbench/src/metadata.rs` | CorelDRAW API metadata reader (version-selected, provenance-tagged) |
| `crates/workbench/src/git.rs` | Read-only Git plumbing via `git2`-equivalent bounded operations |
| `apps/studio/src/language-api.ts` | Typed frontend adapter over new commands |

## Command permission status

| Identifier | Purpose | Read/write | Notes |
|---|---|---|---|
| `language_analyze` | Diagnostics + symbols for one buffer | Read-only (input text, no fs) | Version-tagged |
| `language_completion` | Completion items at offset | Read-only | |
| `language_hover` / `language_signature` | Hover/signature info | Read-only | |
| `language_definition` / `language_references` | Navigation | Read-only | Workspace-index backed |
| `language_workspace_symbols` | Symbol query | Read-only | Bounded results |
| `language_rename_impact` | Rename impact candidates | Read-only | Individually approved T3-10 command; bounded lexical candidates only; no edits |
| `metadata_query` | Version-selected local API metadata | Read-only | Approved and activated 2026-12-01; main window only, no caller path; included in the current exact 25-command ACL |
| `git_status` / `git_diff` | Workspace status/diff | Read-only | Proposed only; exact two-command diff, main window only, inactive pending executable/environment/repository-containment review |
| `git_stage` / `git_commit` | Explicit user-initiated mutations | Write (WorkbenchWrite) | Separate proposal only; inactive pending security evidence/approval; no push/pull/reset/force |

The five original `language_*` commands were approved and activated in T3-07.
`metadata_query` was approved and activated in T3-09. The separately approved
T3-10 `language_rename_impact` command grants report-only lexical candidate
analysis; it does not authorize source edits. Other navigation and Git
commands remain unregistered and require their own reviewed incremental
permission diff.

## Metadata strategy

- **Static API metadata** is generated locally under accepted Option A. No
  dataset or proprietary type-library binaries are shipped or committed.
  Schema v2 extends the T3-08 v1 model; v1 records migrate with newly added
  descriptors explicitly unavailable. `crates/workbench/src/metadata.rs`
  validates and selects local data, while the static browser/inspector never
  claims live COM state. Local extraction is operator-invoked only.
- Version selection: the API Browser selects the target version, and
  metadata-backed assistance uses the same selected value. Unknown builds use
  the nearest same-family local dataset with an explicit fallback marker.
- API browser and inspector render metadata + provenance; live COM inspection
  is explicitly out of scope for Phase 3 (native inspection requires the
  qualified runtime path). Production data access uses the approved,
  read-only permission proposal in
  [PHASE_03_T3_09_PERMISSION_PROPOSAL.md](PHASE_03_T3_09_PERMISSION_PROPOSAL.md).

## Git planning

- Repository discovery: walk up from the workspace root only (contained);
  bounded status via plumbing (no shell-out to arbitrary git; the adapter
  invokes the `git` executable with fixed argument shapes or links a library —
  decided at implementation after dependency approval).
- Status/diff/change indicators: read-only, refreshed on demand and on save.
- Staging and commit: explicit user actions, `WorkbenchWrite` authorization,
  contained paths only; **no push, pull, fetch, reset, rebase, clean, or
  force anything**; credentials are never read, stored, or passed by the app.
- Any new Tauri commands need the incremental permission diff.

## Security and performance acceptance criteria

- Document size limit: analysis refuses documents > 2 MiB (matches Phase 2
  document cap) with a single diagnostic explaining the refusal.
- Workspace indexing limits: ≤ 512 files, ≤ 256 KiB per file, total ≤ 32 MiB
  per index sweep; indexing runs at idle priority and is cancellable.
- Bounded diagnostics: ≤ 200 per document (error recovery may produce many;
  the rest are summarized).
- Stale-result rejection: diagnostics/edits tagged with the buffer version;
  stale results are dropped (tested).
- Parser resource limits: bounded recursion depth (≥ 64 nesting), bounded
  token lookback, guaranteed termination on pathological input (tested with
  synthetic deep/pathological fixtures).
- Malformed source: every parse terminates; recovery produces positioned
  errors; the AST is always well-formed (incomplete nodes marked).
- Untrusted VBA is analysis input only: no evaluation, no macro execution,
  no shell, no network.
- Metadata provenance is always rendered; unknown/unsupported capabilities
  never claim live behavior.
- Workspace trust: analysis of untrusted (restricted) workspaces is
  read-only over local text — no new write authority is created by Phase 3.

## Testing strategy (measurable)

- Golden fixtures: lexer token streams, parser ASTs, recovered-error cases,
  completion lists, hover text — identical verdicts in Rust and TypeScript
  via the established codegen fixture pattern.
- Incomplete-source recovery: fixtures with cut-off blocks, missing `End Sub`,
  unterminated strings, conditional compilation.
- Symbol resolution/navigation: workspace fixture projects with known symbol
  graphs; rename analysis reports affected sites without performing renames.
- Stale-result rejection: inject analysis results for superseded versions and
  assert they are dropped.
- Metadata: version selection matrix (exact match, fallback, unknown),
  provenance rendering.
- Git: status/diff fixtures in disposable repositories; commit via authorized
  command; denial tests for push/reset and for paths outside the workspace.
- Real-window acceptance: diagnostics appear and clear while typing,
  completion works offline, API browser shows provenance, Git indicators
  update — added to `desktop-workbench.mjs`.
- Regression: Phase 0 (141 checks), Phase 1, Phase 2 suites preserved.

## Task sequence (dependency-ordered)

| ID | Task | Depends on |
|---|---|---|
| T3-01 | Contracts: language protocol schema + codegen (diagnostics, symbols, positions) | — |
| T3-02 | `crates/vba-language`: lexer + tokens + fixtures | — |
| T3-03 | Parser + AST + error recovery + fixtures | T3-02 |
| T3-04 | Service façade: versioned analysis, cancellation, debounce, marker integration | T3-03, T3-01 |
| T3-05 | Completion + hover + signature help | T3-04 |
| T3-06 | Workspace indexer: symbols, definitions, references (bounded) | T3-04 |
| T3-07 | Diagnostics pipeline + stale rejection + real-window tests | T3-04 |
| T3-08 | CorelDRAW API metadata generation + version selection | T3-01 |
| T3-09 | API browser + object inspector UI | T3-08 |
| T3-10 | Rename analysis (report-only) | T3-06 |
| T3-11 | Git status/diff (read-only) + change indicators | T3-01 |
| T3-12 | Git staging/commit (authorized) + incremental permission diff | T3-11 |
| T3-13 | Real-window acceptance extension + regression preservation | T3-04..T3-12 |
| T3-14 | Closure evidence, docs, ADR updates, clean-checkout verification | T3-13 |

## Dependencies (proposed — approval required, none installed during planning)

- No new runtime dependencies are required for T3-01..T3-07 (the lexer/parser
  are hand-written per [VBA_LANGUAGE_SERVER](VBA_LANGUAGE_SERVER.md); hand-
  writing avoids the licensing and maintenance burden of a generated-parser
  dependency and keeps the AST serde-serializable for fixtures).
- Git integration (T3-11/T3-12): prefer shelling out to the installed `git`
  executable with fixed argument vectors over introducing `git2` + OpenSSL
  (libgit2's CGO-style build and licensing complexity). Final choice with
  exact version pins presented at implementation review.
- No LSP server dependency: an in-process typed protocol over the existing
  Tauri command boundary is simpler, crash-isolated by the broker, and avoids
  an external process + JSON-RPC stack for a single-client IDE.

## Required operator approvals

1. Incremental Tauri permission diff for the language/Git commands (before activation).
2. Any new dependency with exact versions and licensing (e.g. none planned for the parser; Git strategy choice).
3. Committing the derived CorelDRAW API metadata files (provenance and content review).
4. The Phase 3 implementation authorization itself.

## Explicitly deferred

- Live COM object inspection and macro execution (qualification-gated).
- Automatic rename application, code formatting, refactoring.
- Debugger, visual designer, workflow engine, AI features (later phases).
- Multi-root workspaces and remote analysis.
