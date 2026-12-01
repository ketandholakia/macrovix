# Phase 3 — Language tools checklist

**Status: IN PROGRESS.** T3-01..T3-07 complete on the Phase 2 baseline
(T3-07 language-command activation verified 2026-12-01). Acceptance criteria and
evidence in [PHASE_03_PLAN.md](PHASE_03_PLAN.md); actual results in
[PHASE_03_EVIDENCE.md](PHASE_03_EVIDENCE.md).

- [x] T3-01 Language protocol contracts + codegen (diagnostics, symbols, positions, versioned results).
- [x] T3-02 VBA lexer: tokens, identifier rules, comments, line continuations, conditional compilation; golden fixtures.
- [x] T3-03 VBA parser: modules, classes, forms, procedures, properties, types, enums, With blocks, error recovery; AST fixtures.
- [x] T3-04 Language service façade: versioned analysis, debounce, cancellation, buffer-version gating, marker integration.
- [x] T3-05 Completion, hover, signature help.
- [x] T3-06 Workspace indexer: procedure/module discovery, definitions, references; bounded sweeps.
- [x] T3-07 Diagnostics pipeline: stale-result rejection, bounded counts, real-window tests. **Complete**: the five approved read-only language commands are registered and granted (exact 23-command allowlist), the Monaco providers render version-gated markers, bounded completion, sanitized plain-text hover, signature help and workspace symbols over the existing model registry, and `apps/studio/e2e/desktop-workbench.mjs` proves diagnostics appear/clear/stay current, cross-module completion, hover, signature help, symbol jump, split-group shared markers, marker teardown on close and mock-connected operation (54/54 real-window checks).
- [x] T3-08 CorelDRAW API metadata: version-selected, provenance-tagged, generated files. **Complete (option A)**: `crates/workbench/src/metadata.rs` (bounded, provenance-only-`recorded-evidence` store with exact/fallback/unsupported selection and a capture-time-independent content hash) plus the read-only, non-activating local extractor `tools/compatibility-runner/Export-ApiMetadata.ps1`; 14 deterministic tests. No derived dataset is committed and the extractor is never run by verification.
- [ ] T3-09 API browser + object inspector (static metadata; no live COM claims). UI, schema v2, typed Rust query service and the individually approved `metadata_query` command are implemented. Offline exporter routing and Rust/C# canonical sort defects are corrected; MIDL native-descriptor regressions, shared golden bytes and strict loading of the retained dataset pass. **Not closed:** the final single authorized production attempt crashed with `AccessViolationException`/`0xC0000005` in user-defined descriptor decoding before output. Its authorization is consumed; do not retry or perform further production typelib reads. No production dataset qualified. The main-window allowlist remains exactly 24 commands. See [the permission proposal](PHASE_03_T3_09_PERMISSION_PROPOSAL.md) and [evidence](PHASE_03_EVIDENCE.md).
- [ ] T3-10 Rename analysis (report-only). Pure Rust service implemented over immutable snapshots; command remains unregistered pending separate approval of the proposal in [PHASE_03_T3_10_PERMISSION_PROPOSAL.md](PHASE_03_T3_10_PERMISSION_PROPOSAL.md).
- [ ] T3-11 Git status/diff/change indicators (read-only, contained).
- [ ] T3-12 Git staging/commit (authorized, no push/reset) + incremental permission diff.
- [ ] T3-13 Real-window acceptance extension + Phase 0–2 regression preservation.
- [ ] T3-14 Closure evidence, docs, ADR updates, clean-checkout verification.

## Planning deliverables

- [x] Read the Phase 3 prompt and authoritative specifications against the implemented Phase 2 source.
- [x] Dependency-ordered plan with IDs, architecture, security and performance criteria.
- [x] Proposed dependency strategy (no new parser dependency; Git strategy options with approval required).
- [x] Operator approval of the plan and the single incremental metadata permission diff; no dependency was added. Derived data remains local-only under approved option A; production schema v2 extraction is still blocked.
