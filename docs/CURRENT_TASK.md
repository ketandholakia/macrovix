# Current task - Phase 2 (acceptance gates passed; exit review prepared)

**Phase 0 COMPLETE. Phase 1 COMPLETE ([ADR-034](adr/ADR-034.md)). Phase 2 IN PROGRESS — all operator-approved gates passed this round.**

This round: migration 0005 verified transactionally (3 isolated-DB tests); filesystem final security gate closed ([ADR-035](adr/ADR-035.md) — pinned root/ancestor/target identities, handle-relative commits, reparse refusal, marker-verified interrupted-replacement recovery, 53-bit JS-safe revision tokens; 48 workbench tests); WorkbenchWrite authorization tested (unknown workspace, wrong scope, expiry, revocation, trust removal); FRM/FRX explicit-reference integrity guard; **the reviewed permission diff activated** (exact-allowlist regression tests); production adapter wired to the React workbench; the 21-check real-window acceptance workflow passes (evidence screenshots in `docs/evidence/phase-02/`); **full `scripts/verify.ps1` = exit 0** with all suites green.

**Open operator decision:** the pending CSP `style-src` hash allowance for Monaco's four inline-style blocks ([PHASE_02_PERMISSION_DIFF.md](PHASE_02_PERMISSION_DIFF.md) §6) — no change applied; editing works without it.

**Remaining Phase 2 work:** T2-05 remainder (editor groups/splits, command palette, menus, focus audit), T2-07 remainder (encoding-aware save UI, conflict compare/merge, FRM/FRX dialogs), T2-08 remainder (cursor/selection/scroll restoration, recovery restore/compare/discard UI), T2-09 remainder (command registry, controlled replacement), T2-10 remainder (qualified read-only native state UI), clean-checkout verification (T2-12). Exit review: [PHASE_02_EXIT_REVIEW.md](PHASE_02_EXIT_REVIEW.md).

## Historical Phase 0 milestones

Establish the native feasibility baseline for CorelDRAW Graphics Suite 2021 x64, build 23.5.0.506 (Extended).

The canonical Git repository and pinned x64 .NET SDK are ready. Contract fixtures, type-library extraction and the standalone STA diagnostic passed.

**Read-only attachment gate: 3/3.** After correcting build validation, three fresh local-server activation sessions verified the selected process and build, read application metadata and found zero open documents. Each released all three owned reference scopes and completed normal STA shutdown. No new CorelDRAW process appeared. The prior single attempt is retained as a build-check failure.

**Recovery and rectangle gates complete.** The operator confirmed the Welcome Screen and COM verified zero open documents on the fresh process. Three cases passed with the corrected one-normal-page ownership check, outline-free bounds, ten denied/stale/invalid requests per case and verified disposable cleanup. The final inventory is zero; no unresolved outcome remains. See the [live evidence](PHASE_00_EVIDENCE.md#2026-11-28--welcome-screen-recovery-and-corrected-rectangle-validation). The original identity rejection and historical cleanup failure remain recorded separately.

**Known-source VBA gate complete.** The operator inspected the lab project. All three approved hashes verified, and all 139 automated checks passed. The native macro collection reported zero entries; the restricted source-verified binding invoked the fixed function once and returned `MACROVIX_PHASE_00_OK` as `System.String`. The inventory and hashes stayed unchanged; COM and STA teardown passed. See the [live evidence](PHASE_00_EVIDENCE.md#2026-11-28--source-verified-laboratory-vba-invocation-passed).

**Feasibility baseline and fallback approaches accepted.** Three read-only activations previously verified VBE 7.01 and named VBIDE metadata, but the VBIDE filename did not match the GMS manager path; the probe stopped before components or source. All 141 existing checks passed again without live activation. See the [findings](PHASE_00_ADVANCED_CAPABILITIES.md) and [approved approaches](PHASE_00_EXIT_REVIEW.md#approved-initial-approaches).

The VBA invocation authorization is consumed and the recovery record prevents replay. Deferred native qualification is tracked in the [backlog](BACKLOG.md#deferred-native-qualification).
