# Current task - Phase 2 (stopped at the Tauri permission review gate)

**Phase 0 COMPLETE. Phase 1 COMPLETE ([ADR-034](adr/ADR-034.md)). Phase 2 IN PROGRESS.**

Completed this round: T2-04 filesystem security reconciliation (handle-relative commit operations — pinned mutation targets with READ-only sharing, workspace-root identity guard, reparse-point refusal, FRM/FRX paired rename/delete with rollback, stale-aside crash-recovery refusal; 33 workbench tests), T2-03 persistence layer (project registration, bounded recent history, validated session/layout snapshots, recovery quotas that refuse instead of discarding, workspace preferences via additive migration 0004; 39 workbench tests), typed workbench Tauri commands with two-gated authorization (13 studio tests), additive migration 0005 widening the grants scope CHECK.

**Stopped for operator review: the exact Tauri capability permission diff** in [PHASE_02_PERMISSION_DIFF.md](PHASE_02_PERMISSION_DIFF.md). Production grants are NOT activated; the static test `workbench_mutation_commands_are_not_granted_yet` enforces the pre-approval state. Review items bundled with the diff: migration 0005 (grants scope CHECK rebuild), the `Scope::WorkbenchWrite` authorization gate, and the CSP status (unchanged — no weakening proposed).

Remaining Phase 2 work after the gate: T2-05 checklist reconciliation (editor groups/splits, command palette, menus, focus management, persistent layout), T2-07 file/document management UI, T2-08 editor session restoration, T2-09 command registry/palette/search, T2-10 native status integration, Monaco real-window verification with screenshots, and the full `scripts/verify.ps1` pipeline.

## Historical Phase 0 milestones

Establish the native feasibility baseline for CorelDRAW Graphics Suite 2021 x64, build 23.5.0.506 (Extended).

The canonical Git repository and pinned x64 .NET SDK are ready. Contract fixtures, type-library extraction and the standalone STA diagnostic passed.

**Read-only attachment gate: 3/3.** After correcting build validation, three fresh local-server activation sessions verified the selected process and build, read application metadata and found zero open documents. Each released all three owned reference scopes and completed normal STA shutdown. No new CorelDRAW process appeared. The prior single attempt is retained as a build-check failure.

**Recovery and rectangle gates complete.** The operator confirmed the Welcome Screen and COM verified zero open documents on the fresh process. Three cases passed with the corrected one-normal-page ownership check, outline-free bounds, ten denied/stale/invalid requests per case and verified disposable cleanup. The final inventory is zero; no unresolved outcome remains. See the [live evidence](PHASE_00_EVIDENCE.md#2026-11-28--welcome-screen-recovery-and-corrected-rectangle-validation). The original identity rejection and historical cleanup failure remain recorded separately.

**Known-source VBA gate complete.** The operator inspected the lab project. All three approved hashes verified, and all 139 automated checks passed. The native macro collection reported zero entries; the restricted source-verified binding invoked the fixed function once and returned `MACROVIX_PHASE_00_OK` as `System.String`. The inventory and hashes stayed unchanged; COM and STA teardown passed. See the [live evidence](PHASE_00_EVIDENCE.md#2026-11-28--source-verified-laboratory-vba-invocation-passed).

**Feasibility baseline and fallback approaches accepted.** Three read-only activations previously verified VBE 7.01 and named VBIDE metadata, but the VBIDE filename did not match the GMS manager path; the probe stopped before components or source. All 141 existing checks passed again without live activation. See the [findings](PHASE_00_ADVANCED_CAPABILITIES.md) and [approved approaches](PHASE_00_EXIT_REVIEW.md#approved-initial-approaches).

The VBA invocation authorization is consumed and the recovery record prevents replay. Deferred native qualification is tracked in the [backlog](BACKLOG.md#deferred-native-qualification).
