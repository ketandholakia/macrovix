# Phase 3 — Language tools checklist

**Status: COMPLETE (closed 2026-12-02, [ADR-039](adr/ADR-039.md)).** T3-01..T3-14 are complete and formally accepted. T3-09's
single authorized production extraction, strict local loader, production-data
real-window checks and full verification passed. T3-12's production mutation
slice is accepted; T3-14 fresh-clone verification passed. The production ACL
is exactly 29 entries. Acceptance criteria and evidence in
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
- [x] T3-12 Git staging/commit (authorized, no push/reset) + incremental permission diff. Exactly `git_stage` / `git_commit` and `allow-git-stage` / `allow-git-commit` are registered and main-window-only; exact ACL is 29. Production real-window mutation acceptance passes **19/19**; Rust workspace mutation and containment/recovery tests pass. See [proposal and evidence](PHASE_03_T3_12_PERMISSION_PROPOSAL.md).
- [x] T3-13 Real-window acceptance extension + Phase 0–2 regression preservation. `desktop-workbench.mjs` passes **71 checks**, Git inspection passes **6/6**, Git mutation acceptance passes **19/19**, and `scripts/verify.ps1` exits 0 with the exact 29-entry ACL.
- [x] T3-14 Closure evidence, docs, ADR updates, clean-checkout verification. Fresh clone at `72d758cef2f519061fbd9ee0cc674596dcebcf71` passed `scripts/verify.ps1` and production-window acceptance; final evidence is in [PHASE_03_EXIT_REVIEW.md](PHASE_03_EXIT_REVIEW.md).

## Planning deliverables

- [x] Read the Phase 3 prompt and authoritative specifications against the implemented Phase 2 source.
- [x] Dependency-ordered plan with IDs, architecture, security and performance criteria.
- [x] Proposed dependency strategy (no new parser dependency; Git strategy options with approval required).
- [x] Operator approval of the plan and the single incremental metadata permission diff; no dependency was added. Derived data remains local-only under approved option A; production schema v2 extraction is still blocked.
