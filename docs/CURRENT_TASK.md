# Current task - Phase 3 language tools (Phase 2 CLOSED)

**Phase 0 COMPLETE. Phase 1 COMPLETE. Phase 2 COMPLETE ([ADR-036](adr/ADR-036.md), closed 2026-11-30). Phase 3 IN PROGRESS — T3-01..T3-08 complete; T3-09 offline exporter and canonicalization defects are corrected and synthetically verified, while production qualification remains pending. T3-10 has a report-only service implementation; its command permission is proposed but not activated.**

Phase 2 closed after the mandatory-feature round and final reconciliation: encoding-aware editing, recovery autosave/restore/compare/discard, conflict diff workflows, editor groups with shared models, controlled replacement with preview-revision semantics, the approved `style-src-attr 'unsafe-inline'` CSP allowance ([ADR-037](adr/ADR-037.md)), 38/38 real-window acceptance checks, full pipeline exit 0 (2026-11-30, twice), clean-checkout verification PASS.

**Active:** T3-09 API Browser/object inspector, static metadata only. The user approved and activated only `metadata_query` (24-command main-window allowlist). The offline exporter now scans descriptors on dual interfaces, records aggregate extraction counters, and refuses member-empty results. A MIDL-generated native typelib regression passes; Rust and C# match shared canonical golden bytes. The retained rejected dataset now passes the unchanged strict Rust loader after matching canonical sort order. No production type library was accessed during this recovery, the previous extraction authorization remains consumed, and T3-09 stays open pending a separately authorized production qualification run. T3-10’s report-only service is pure Rust over immutable workspace snapshots; its separate command proposal is not activated.

T3-07 delivered and verified: five approved read-only language commands (exact allowlist 18 → 23, main window, zero filesystem scope), Rust-side authorization, buffer-version and sequence-gated diagnostics, Monaco markers/completion/hover/signature/workspace symbols over the existing model registry, 54/54 real-window checks, `verify.ps1` exit 0, Phase 0 regression 141/141.

T3-08 delivered: `crates/workbench/src/metadata.rs` (bounded, provenance-only store with exact/fallback/unsupported selection, canonical order and content hash) and `tools/compatibility-runner/Export-ApiMetadata.ps1` (read-only `LoadTypeLibEx(REGKIND_NONE)`, explicit operator request only). Local extraction evidence: 728 types / 4,106 members, deterministic across runs; the dataset is local machine data and is not committed. See [PHASE_03_METADATA_REVIEW.md](PHASE_03_METADATA_REVIEW.md).

## Historical Phase 0 milestones

Establish the native feasibility baseline for CorelDRAW Graphics Suite 2021 x64, build 23.5.0.506 (Extended).

The canonical Git repository and pinned x64 .NET SDK are ready. Contract fixtures, type-library extraction and the standalone STA diagnostic passed.

**Read-only attachment gate: 3/3.** After correcting build validation, three fresh local-server activation sessions verified the selected process and build, read application metadata and found zero open documents. Each released all three owned reference scopes and completed normal STA shutdown. No new CorelDRAW process appeared. The prior single attempt is retained as a build-check failure.

**Recovery and rectangle gates complete.** The operator confirmed the Welcome Screen and COM verified zero open documents on the fresh process. Three cases passed with the corrected one-normal-page ownership check, outline-free bounds, ten denied/stale/invalid requests per case and verified disposable cleanup. The final inventory is zero; no unresolved outcome remains. See the [live evidence](PHASE_00_EVIDENCE.md#2026-11-28--welcome-screen-recovery-and-corrected-rectangle-validation). The original identity rejection and historical cleanup failure remain recorded separately.

**Known-source VBA gate complete.** The operator inspected the lab project. All three approved hashes verified, and all 139 automated checks passed. The native macro collection reported zero entries; the restricted source-verified binding invoked the fixed function once and returned `MACROVIX_PHASE_00_OK` as `System.String`. The inventory and hashes stayed unchanged; COM and STA teardown passed. See the [live evidence](PHASE_00_EVIDENCE.md#2026-11-28--source-verified-laboratory-vba-invocation-passed).

**Feasibility baseline and fallback approaches accepted.** Three read-only activations previously verified VBE 7.01 and named VBIDE metadata, but the VBIDE filename did not match the GMS manager path; the probe stopped before components or source. All 141 existing checks passed again without live activation. See the [findings](PHASE_00_ADVANCED_CAPABILITIES.md) and [approved approaches](PHASE_00_EXIT_REVIEW.md#approved-initial-approaches).

The VBA invocation authorization is consumed and the recovery record prevents replay. Deferred native qualification is tracked in the [backlog](BACKLOG.md#deferred-native-qualification).
