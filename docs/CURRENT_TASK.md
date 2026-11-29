# Current task — Phase 2 planning (core IDE)

**Phase 0 COMPLETE. Phase 1 COMPLETE (closed 2026-11-30, [ADR-034](adr/ADR-034.md)). Phase 2 PLANNING.** The qualified read-only native handshake passed on the hardened production build (2026-11-29, PID 30372, build 23.5.0.506): activation `S_OK` in 7.4588 ms, window ownership verified, zero open drawings, filter restored, 3/3 references released, unchanged census/GMS/artifacts. The operator approved the Phase 1 exit: **GO FOR PHASE 2 (planning; implementation not yet authorized).**

**Next task:** obtain operator approval of the [Phase 2 plan](PHASE_02_PLAN.md) — the dependency-ordered 12-task core-IDE plan (workbench shell, project/workspace system, secure file services, Monaco 0.58.0 editor, editor-session persistence, command registry/search, native status surface), including the Monaco pin, the new Tauri capability grants, any CSP change and the `0003_workbench` migration content. No Phase 2 implementation, dependency installation or CorelDRAW activation is authorized yet.

## Historical Phase 0 milestones

Establish the native feasibility baseline for CorelDRAW Graphics Suite 2021 x64, build 23.5.0.506 (Extended).

The canonical Git repository and pinned x64 .NET SDK are ready. Contract fixtures, type-library extraction and the standalone STA diagnostic passed.

**Read-only attachment gate: 3/3.** After correcting build validation, three fresh local-server activation sessions verified the selected process and build, read application metadata and found zero open documents. Each released all three owned reference scopes and completed normal STA shutdown. No new CorelDRAW process appeared. The prior single attempt is retained as a build-check failure.

**Recovery and rectangle gates complete.** The operator confirmed the Welcome Screen and COM verified zero open documents on the fresh process. Three cases passed with the corrected one-normal-page ownership check, outline-free bounds, ten denied/stale/invalid requests per case and verified disposable cleanup. The final inventory is zero; no unresolved outcome remains. See the [live evidence](PHASE_00_EVIDENCE.md#2026-11-28--welcome-screen-recovery-and-corrected-rectangle-validation). The original identity rejection and historical cleanup failure remain recorded separately.

**Known-source VBA gate complete.** The operator inspected the lab project. All three approved hashes verified, and all 139 automated checks passed. The native macro collection reported zero entries; the restricted source-verified binding invoked the fixed function once and returned `MACROVIX_PHASE_00_OK` as `System.String`. The inventory and hashes stayed unchanged; COM and STA teardown passed. See the [live evidence](PHASE_00_EVIDENCE.md#2026-11-28--source-verified-laboratory-vba-invocation-passed).

**Feasibility baseline and fallback approaches accepted.** Three read-only activations previously verified VBE 7.01 and named VBIDE metadata, but the VBIDE filename did not match the GMS manager path; the probe stopped before components or source. All 141 existing checks passed again without live activation. See the [findings](PHASE_00_ADVANCED_CAPABILITIES.md) and [approved approaches](PHASE_00_EXIT_REVIEW.md#approved-initial-approaches).

The VBA invocation authorization is consumed and the recovery record prevents replay. Deferred native qualification is tracked in the [backlog](BACKLOG.md#deferred-native-qualification).
