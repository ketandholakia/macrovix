# Current task - Phase 5 Stage F1 sign-off chain complete; Stage F2-R1 qualification PASSED

**Phase 0–4 COMPLETE ([ADR-040](adr/ADR-040.md)). Phase 5 IN PROGRESS (Stages A–E qualified restricted external-runtime behavior; Stage F1 controlled C# build dispatch implemented and verified — `verify.ps1` exit 0, packaged host E2E PASS, exact-commit clean-checkout PASS at `04f69d2` on 2026-12-28, [PHASE_05_F1R7_PACKAGED_QUALIFICATION.md](PHASE_05_F1R7_PACKAGED_QUALIFICATION.md) — pending operator formal F1 sign-off; F2/F3 durable persistence ([ADR-047](adr/ADR-047.md) accepted) implemented and tested in the coding-agent environment; F2-R1 live `netcoredbg` host qualification **PASSED 33/33** (2026-12-29, real window, watchdog containment, ADR-047 crash/restart loop; [PHASE_05_F2R1_DEBUG_QUALIFICATION.md](PHASE_05_F2R1_DEBUG_QUALIFICATION.md), [ADR-048](adr/ADR-048.md): `debug_external_resolve_recovery` + 48-entry ACL). `NQ-03b` `UNKNOWN` preserved; native gates `NQ-03b`/`NQ-07`/`NQ-08` remain open. Active production ACL is **48** ([ADR-045](adr/ADR-045.md), [ADR-046](adr/ADR-046.md), [ADR-048](adr/ADR-048.md)), main-window only; ACL membership is not dispatch authorization — `NETCOREDBG_DEBUGGER_ENABLED`, `DEBUGPY_DEBUGGER_ENABLED`, `EXTERNAL_BATCH_ENABLED`, `EXTERNAL_DEBUGGER_ENABLED` all remain `false`.**

**Next:** F3 host qualification (`EXTERNAL_BATCH_ENABLED` lab-flip pattern), then Phase 5 exit review and closure ADR once the operator signs off F1 and native gates are resolved. Stage F2 production activation remains a separate operator decision ([ADR-048](adr/ADR-048.md) authorizes the recovery command only).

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
