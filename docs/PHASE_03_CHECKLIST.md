# Phase 3 — Language tools checklist

**Status: IN PROGRESS.** T3-01..T3-08 and T3-10 are complete; T3-09 remains
**IN PROGRESS / NOT QUALIFIED** pending separate future production authorization.
T3-11 has an offline read-only service prototype, but its production permission
proposal is not approved. Acceptance criteria and evidence in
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
- [ ] T3-09 API browser + object inspector (static metadata; no live COM claims). UI, schema v2, typed Rust query service and the individually approved `metadata_query` command are implemented. Offline exporter routing and Rust/C# canonical sort defects are corrected. The single authorized production attempt crashed with `AccessViolationException`/`0xC0000005` while decoding `VT_USERDEFINED`; its authorization is consumed. The offline reader now treats `TYPEDESC.lpValue` as the 32-bit `HREFTYPE` union scalar (not an address), resolves it through the owning `ITypeInfo`, bounds nested descriptors, tracks native descriptor/RCW ownership and writes bounded crash checkpoints; expanded synthetic MIDL tests pass. **Not closed:** no production dataset qualified; do not retry or access the production typelib. See [evidence](PHASE_03_EVIDENCE.md).
- [x] T3-10 Rename analysis (report-only). Pure Rust service, strict generated request/result contracts, the individually approved `language_rename_impact` / `allow-language-rename-impact` main-window permission, Rust-authorized handler, frontend adapter and report-only UI are implemented. Exact production ACL is 25 permissions. Full verification and extended real-window acceptance passed, including a positive indexed cross-module call-site report and absence of any mutation action. No rename mutation exists. See [the approved scope](PHASE_03_T3_10_PERMISSION_PROPOSAL.md) and [evidence](PHASE_03_EVIDENCE.md).
- [ ] T3-11 Git status/diff/change indicators (read-only, contained). **Prototype only:** fixed-argv Rust service and four synthetic Git tests pass; not registered or callable from the UI. Exact `git_status` / `git_diff` permission proposal awaits approval; see [proposal](PHASE_03_T3_11_PERMISSION_PROPOSAL.md).
- [ ] T3-12 Git staging/commit (authorized, no push/reset) + incremental permission diff. **Not implemented or registered:** separate stage/commit permission and hook-policy proposal awaits approval; see [proposal](PHASE_03_T3_12_PERMISSION_PROPOSAL.md).
- [ ] T3-13 Real-window acceptance extension + Phase 0–2 regression preservation. T3-10's final extended suite passes 71/71; remaining Git-window acceptance depends on approval and activation of T3-11/T3-12.
- [ ] T3-14 Closure evidence, docs, ADR updates, clean-checkout verification.

## Planning deliverables

- [x] Read the Phase 3 prompt and authoritative specifications against the implemented Phase 2 source.
- [x] Dependency-ordered plan with IDs, architecture, security and performance criteria.
- [x] Proposed dependency strategy (no new parser dependency; Git strategy options with approval required).
- [x] Operator approval of the plan and the single incremental metadata permission diff; no dependency was added. Derived data remains local-only under approved option A; production schema v2 extraction is still blocked.
