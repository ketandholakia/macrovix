# Current task - Phase 5 offline/mock milestone complete (Gates T5-05 / T5-08 / T5-09)

**Phase 0–4 COMPLETE ([ADR-040](adr/ADR-040.md)). Phase 5 IN PROGRESS (Stage A `33 -> 39` ACL, restricted Stage B + authorization hardening for reviewed synthetic `.NET 10.0.15` & `Node v26.13.1` workers `23/23`, `AuthoritativeExecutionPreview`, handle-locked `StagedArtifact`, test-only workspace-script feasibility `2/2`, `0008_external_runtime_consent.sql` `3/3`, `RecoveryWitnessToken`, `ArtworkTargetValidator`, `NQ-01`–`NQ-02`, [ADR-041](adr/ADR-041.md), [ADR-042](adr/ADR-042.md), [ADR-043](adr/ADR-043.md), and `NQ-04` offline complete; `NQ-03b` `UNKNOWN` preserved, `NQ-03b`/`NQ-07`/`NQ-08`/unrestricted workspace scripts/Python/debuggers remain gated). Active production ACL is 39 (`main` window only).**

**Next:** Review and approve [PHASE_05_T5_05_EXTERNAL_RUNTIME_PROPOSAL.md](PHASE_05_T5_05_EXTERNAL_RUNTIME_PROPOSAL.md), [PHASE_05_T5_08_NATIVE_QUALIFICATION_PROPOSAL.md](PHASE_05_T5_08_NATIVE_QUALIFICATION_PROPOSAL.md), and [PHASE_05_T5_09_PERMISSION_PROPOSAL.md](PHASE_05_T5_09_PERMISSION_PROPOSAL.md) (incl. `0007_execution_runtime.sql` and `33 -> 40` ACL).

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
