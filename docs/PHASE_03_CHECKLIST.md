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
- [ ] T3-08 CorelDRAW API metadata: version-selected, provenance-tagged, generated files. **In progress — review package published ([PHASE_03_METADATA_REVIEW.md](PHASE_03_METADATA_REVIEW.md)); derived content awaits operator acceptance, so no dataset is committed.**
- [ ] T3-09 API browser + object inspector (static metadata; no live COM claims).
- [ ] T3-10 Rename analysis (report-only).
- [ ] T3-11 Git status/diff/change indicators (read-only, contained).
- [ ] T3-12 Git staging/commit (authorized, no push/reset) + incremental permission diff.
- [ ] T3-13 Real-window acceptance extension + Phase 0–2 regression preservation.
- [ ] T3-14 Closure evidence, docs, ADR updates, clean-checkout verification.

## Planning deliverables

- [x] Read the Phase 3 prompt and authoritative specifications against the implemented Phase 2 source.
- [x] Dependency-ordered plan with IDs, architecture, security and performance criteria.
- [x] Proposed dependency strategy (no new parser dependency; Git strategy options with approval required).
- [ ] Operator approval of the plan, the incremental permission diff, any dependency and the derived metadata content.
