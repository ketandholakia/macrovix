# Current task — Phase 1 foundation: contracts, lifecycle, desktop verification

**Phase 0 COMPLETE. GO FOR PHASE 1** ([ADR-031](adr/ADR-031.md)). The initial development/native integration baseline is CorelDRAW 2021.5 x64 build 23.5.0.506. Primary qualification remains a future compatibility and release gate.

**Phase 1 is in progress and not complete.** The prerequisite gate passed and all five toolchain smoke tests passed. Implemented and tested so far: three locked workspaces, protocol-version and per-method bridge contracts with deterministic TS/Rust/C# generation and cross-language golden fixtures, a transport ingress gate (`-32601`/`-32602`/`-32603`), Rust capability/trust/SQLite layers plus a provenance-checked default-deny capability registry and bounded redacted diagnostics, the authenticated named-pipe transport, a separate .NET mock bridge, the production .NET host with a bounded STA dispatcher and metadata-only installation discovery, workspace path containment, a Tauri/React shell, `doctor.ps1`/`verify.ps1`, and a dispatch-only CI workflow. `scripts/verify.ps1` passes end to end, including six cross-process IPC tests (backpressure, restart, stale generation), both desktop smokes against the real production window, and the 141-check Phase 0 regression.

**Next task:** obtain operator approval of the Phase 1 exit decision ([PHASE_01_EXIT_REVIEW.md](PHASE_01_EXIT_REVIEW.md)) — the qualified read-only native handshake passed with complete cleanup evidence. Remaining housekeeping: the 13 temporary `minimumReleaseAgeExclude` entries are removed automatically at 15:06:19Z with a frozen-install/audit/verify rerun (first removal attempt at 12:08 UTC was correctly blocked; packages were still inside the 24-hour window), and the CI workflow has never executed on a runner (dispatch-only; run if runner availability permits). Do not begin Phase 2 before the exit approval.

## Historical Phase 0 milestones

Establish the native feasibility baseline for CorelDRAW Graphics Suite 2021 x64, build 23.5.0.506 (Extended).

The canonical Git repository and pinned x64 .NET SDK are ready. Contract fixtures, type-library extraction and the standalone STA diagnostic passed.

**Read-only attachment gate: 3/3.** After correcting build validation, three fresh local-server activation sessions verified the selected process and build, read application metadata and found zero open documents. Each released all three owned reference scopes and completed normal STA shutdown. No new CorelDRAW process appeared. The prior single attempt is retained as a build-check failure.

**Recovery and rectangle gates complete.** The operator confirmed the Welcome Screen and COM verified zero open documents on the fresh process. Three cases passed with the corrected one-normal-page ownership check, outline-free bounds, ten denied/stale/invalid requests per case and verified disposable cleanup. The final inventory is zero; no unresolved outcome remains. See the [live evidence](PHASE_00_EVIDENCE.md#2026-11-28--welcome-screen-recovery-and-corrected-rectangle-validation). The original identity rejection and historical cleanup failure remain recorded separately.

**Known-source VBA gate complete.** The operator inspected the lab project. All three approved hashes verified, and all 139 automated checks passed. The native macro collection reported zero entries; the restricted source-verified binding invoked the fixed function once and returned `MACROVIX_PHASE_00_OK` as `System.String`. The inventory and hashes stayed unchanged; COM and STA teardown passed. See the [live evidence](PHASE_00_EVIDENCE.md#2026-11-28--source-verified-laboratory-vba-invocation-passed).

**Feasibility baseline and fallback approaches accepted.** Three read-only activations previously verified VBE 7.01 and named VBIDE metadata, but the VBIDE filename did not match the GMS manager path; the probe stopped before components or source. All 141 existing checks passed again without live activation. See the [findings](PHASE_00_ADVANCED_CAPABILITIES.md) and [approved approaches](PHASE_00_EXIT_REVIEW.md#approved-initial-approaches).

The VBA invocation authorization is consumed and the recovery record prevents replay. Deferred native qualification is tracked in the [backlog](BACKLOG.md#deferred-native-qualification).
