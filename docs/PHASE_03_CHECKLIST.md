# Phase 3 — Language tools checklist

**Status: IN PROGRESS.** T3-01..T3-11 are complete. T3-09's single authorized
production extraction, strict local loader, production-data real-window checks
and full verification passed. T3-14 clean-checkout evidence remains pending.
T3-11 has exactly two activated read-only Git permissions. Acceptance criteria and evidence in
[PHASE_03_PLAN.md](PHASE_03_PLAN.md); actual results in
[PHASE_03_EVIDENCE.md](PHASE_03_EVIDENCE.md).

- [x] T3-01 Language protocol contracts + codegen (diagnostics, symbols, positions, versioned results).
- [x] T3-02 VBA lexer: tokens, identifier rules, comments, line continuations, conditional compilation; golden fixtures.
- [x] T3-03 VBA parser: modules, classes, forms, procedures, properties, types, enums, With blocks, error recovery; AST fixtures.
- [x] T3-04 Language service façade: versioned analysis, debounce, cancellation, buffer-version gating, marker integration.
- [x] T3-05 Completion, hover, signature help.
- [x] T3-06 Workspace indexer: procedure/module discovery, definitions, references; bounded sweeps.
- [x] T3-07 Diagnostics pipeline: stale-result rejection, bounded counts, real-window tests. **Complete**: the five approved read-only language commands are registered and granted (exact 23-command allowlist), the Monaco providers render version-gated markers, bounded completion, sanitized plain-text hover, signature help and workspace symbols over the existing model registry, and `apps/studio/e2e/desktop-workbench.mjs` proves diagnostics appear/clear/stay current, cross-module completion, hover, signature help, symbol jump, split-group shared markers, marker teardown on close and mock-connected operation (54/54 real-window checks).
- [x] T3-08 CorelDRAW API metadata: version-selected, provenance-tagged, generated files. **Complete (option A)**: `crates/workbench/src/metadata.rs` (bounded, provenance-only-`recorded-evidence` store with exact/fallback/unsupported selection and a capture-time-independent content hash) plus the read-only, non-activating local extractor `tools/compatibility-runner/Export-ApiMetadata.ps1`; 14 deterministic tests. No derived dataset is committed and the extractor is never run by verification.
- [x] T3-09 API browser + object inspector (static metadata; no live COM claims). The single newly authorized extraction passed identity preflight and completed once; the 728-type/5,212-member result passed strict Rust loading, six production-data local-window checks and full verification. T3-08's 4,106 member keys are all preserved; added entries are property accessors. T3-09 is complete within local-only static metadata scope; no further production reads/extractions are authorized. Metadata stays local-only. See [evidence](PHASE_03_EVIDENCE.md).
- [x] T3-10 Rename analysis (report-only). Pure Rust service, strict generated request/result contracts, the individually approved `language_rename_impact` / `allow-language-rename-impact` main-window permission, Rust-authorized handler, frontend adapter and report-only UI are implemented. Exact production ACL is 25 permissions. Full verification and extended real-window acceptance passed, including a positive indexed cross-module call-site report and absence of any mutation action. No rename mutation exists. See [the approved scope](PHASE_03_T3_10_PERMISSION_PROPOSAL.md) and [evidence](PHASE_03_EVIDENCE.md).
- [x] T3-11 Git status/diff/change indicators (read-only, contained). Exact absolute executable/version pin, sanitized child environment, fail-closed repository/filter policy, two typed authorized commands, and read-only UI are integrated. Exactly `git_status` and `git_diff` were added (ACL 25 → 27); see [proposal](PHASE_03_T3_11_PERMISSION_PROPOSAL.md) and evidence. No Git mutation permission is active.
- [ ] T3-12 Git staging/commit (authorized, no push/reset) + incremental permission diff. Conditional approval is recorded, but production handlers and mutation permissions remain inactive pending actual active-Git subprocess containment, phase-specific interruption, and recovery-quiescence qualification. The ACL remains exactly 27; see [proposal and Windows containment evidence](PHASE_03_T3_12_PERMISSION_PROPOSAL.md#windows-subprocess-containment-recovery-2026-12-02).
- [x] T3-13 Real-window acceptance extension + Phase 0–2 regression preservation. The extended production-window suite passes **71/71**, T3-11 Git-window acceptance passes **6/6**, and the full verification pipeline passes with the exact 27-command ACL. No Git mutation is available.
- [ ] T3-14 Closure evidence, docs, ADR updates, clean-checkout verification.

## Planning deliverables

- [x] Read the Phase 3 prompt and authoritative specifications against the implemented Phase 2 source.
- [x] Dependency-ordered plan with IDs, architecture, security and performance criteria.
- [x] Proposed dependency strategy (no new parser dependency; Git strategy options with approval required).
- [x] Operator approval of the plan and the single incremental metadata permission diff; no dependency was added. Derived data remains local-only under approved option A; production schema v2 extraction is still blocked.
