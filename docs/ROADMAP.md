# MacroVix — Roadmap

Status: proposed baseline v0.1; native capabilities require qualification.

## Phase 0 - Feasibility
Status: **COMPLETE**. See [ADR-031](adr/ADR-031.md).
Scope: Discover installations; prove STA attach and disposable shape; probe VBA/GMS/forms/debugger/Companion.

Exit gate: Evidence report and fallback decisions.

Dependency: none; inspect environment first.

## Phase 1 — Foundation
Status: **COMPLETE** (closed 2026-11-30; see [ADR-034](adr/ADR-034.md) and the [implementation plan](PHASE_01_PLAN.md)).
Scope: Initialize toolchains, contracts, mock bridge, authenticated IPC, settings and trust.
Exit gate: Mock and qualified native handshake. **Satisfied**: the qualified read-only handshake passed 2026-11-29 ([ADR-033](adr/ADR-033.md)); Phase 0's 141 checks preserved.

Dependency: Phase 0 exit gate is satisfied. Initial native development uses the qualified Extended-tier lab build.

## Phase 2 — Core IDE
Status: **COMPLETE** (closed 2026-11-30; see [ADR-036](adr/ADR-036.md) and the [exit review](PHASE_02_EXIT_REVIEW.md)).
Scope delivered: Workbench, project files, Monaco, encoding-aware source editing, conflict and recovery workflows, controlled replacement, command registry/palette, native status representation. API browser and native macro/C# run remain qualification-gated (later-phase scope per the Phase 2 plan).

Exit gate: End-to-end authorized run — **satisfied**: 38/38 real-window acceptance checks, full pipeline exit 0, clean-checkout verification PASS.

## Phase 3 — Language tools
Status: **COMPLETE** (closed 2026-12-02; see [ADR-039](adr/ADR-039.md) and the [exit review](PHASE_03_EXIT_REVIEW.md)).
Scope: VBA parser/LSP, metadata, inspector, Git and tests.

Exit gate: Version-aware diagnostics and completion — **satisfied**: 71 real-window workbench checks, 6/6 Git inspection, 19/19 Git mutation, 6/6 local metadata qualification, full `verify.ps1` and fresh-clone verification PASS.

Dependency: Phase 2 exit gate — **satisfied**.

## Phase 4 — Visual tools
Status: **COMPLETE** (closed 2026-12-02; see [ADR-040](adr/ADR-040.md) and [PHASE_04_EXIT_REVIEW.md](PHASE_04_EXIT_REVIEW.md)).
Scope: Form IR/runtime, graph editor/interpreter.

Exit gate: Validated visual automation — **satisfied**: 11/11 visual acceptance, 71/71 workbench, 6/6 Git inspection, 19/19 Git mutation, 31/31 Studio ACL (33 entries), operator interactive `verify.ps1` & `clean-checkout-verify.ps1` (`cc33d9b`) exit 0.

Dependency: Phase 3 exit gate — **satisfied**.

## Phase 5 — Professional runtimes
Status: **COMPLETE** (closed 2026-12-29; see [ADR-053](adr/ADR-053.md) and the [exit review](PHASE_05_EXIT_REVIEW.md)). Delivered under the accepted Option B restricted external-runtime scope ([ADR-044](adr/ADR-044.md)). Stages A–E have prior restricted-runtime qualification evidence. Stage F1/F1-R/F1-C/F1-R5 controlled C# builds and Job Object watchdog recovery (`0012`, `0013`, `macrovix-job-watchdog.exe`, `build_workspace_status`, `build_workspace_resolve_recovery`, Build UI recovery) are implemented and verified in the coding-agent environment, with prior host qualification on the earlier build (`verify.ps1` exit 0, `21/21` F1 E2E, `16/16` recovery E2E) and standalone portable release packaging re-cut, the packaged host E2E passed on the build host, and the exact-commit clean-checkout verification passed at `04f69d2` (all 2026-12-28; [PHASE_05_F1R7_PACKAGED_QUALIFICATION.md](PHASE_05_F1R7_PACKAGED_QUALIFICATION.md)); F2/F3 dispatch remains disabled; F2-R1 live netcoredbg host qualification **PASSED 33/33** (2026-12-29, real window, watchdog containment, ADR-047 crash/restart loop, [ADR-048](adr/ADR-048.md) recovery command; [PHASE_05_F2R1_DEBUG_QUALIFICATION.md](PHASE_05_F2R1_DEBUG_QUALIFICATION.md)); F2/F3 durable persistence (`0014_external_batch_persistence.sql`, `0015_debug_process_witnesses.sql` with F1-parity `--purpose debug` watchdog evidence and cross-restart recovery resolution) is implemented and verified in the coding-agent environment ([ADR-047](adr/ADR-047.md)); Slice F3-R0 execution recovery resolution (`0016_execution_process_witnesses.sql`, pre-resume witness capture at all dispatch sites, `execution_resolve_recovery`) is implemented and live-qualified 26/26 (2026-12-29, real windows, no gate flips; [ADR-049](adr/ADR-049.md), [PHASE_05_F3R0_EXECUTION_RECOVERY_QUALIFICATION.md](PHASE_05_F3R0_EXECUTION_RECOVERY_QUALIFICATION.md)); Slice F3-R1 batch recovery resolution (`batch_external_resolve_recovery`, recovery command not gated on the dispatch flag, plus the ADR-047 synthetic batch item binding fix) is implemented and live-qualified 31/31 (2026-12-29, real windows, temporary uncommitted `EXTERNAL_BATCH_ENABLED` lab flip with restoration proven; [ADR-050](adr/ADR-050.md), [PHASE_05_F3R1_BATCH_QUALIFICATION.md](PHASE_05_F3R1_BATCH_QUALIFICATION.md)); Slice F1-R8 VB.NET controlled workspace build (`BuildLanguage` extension partition, staged `.vbproj`, no migration/ACL change) is implemented and live-qualified 20/20 real-window (2026-12-29; [ADR-051](adr/ADR-051.md), [PHASE_05_F1R8_VB_BUILD_QUALIFICATION.md](PHASE_05_F1R8_VB_BUILD_QUALIFICATION.md)). The active main-window ACL has 50 entries ([ADR-045](adr/ADR-045.md), [ADR-046](adr/ADR-046.md), [ADR-048](adr/ADR-048.md), [ADR-049](adr/ADR-049.md), [ADR-050](adr/ADR-050.md)). Native gates `NQ-03b`, `NQ-07`, `NQ-08` remain open; ADR-044 is accepted (2026-12-29, Option B restricted external-runtime release). See [PHASE_05_PLAN.md](PHASE_05_PLAN.md), [PHASE_05_COMPLETION_MATRIX.md](PHASE_05_COMPLETION_MATRIX.md), [PHASE_05_F1C_CLOSURE_EVIDENCE.md](PHASE_05_F1C_CLOSURE_EVIDENCE.md), and [PHASE_05_F1R5_WATCHDOG_VERIFICATION.md](PHASE_05_F1R5_WATCHDOG_VERIFICATION.md).
Scope: Python/VB.NET/JS, DAP, batch, verified GMS.

Exit gate: Runtime and debugger qualification — **satisfied for the delivered scope** ([ADR-044](adr/ADR-044.md) Option B): T5-11 interactive `verify.ps1` **exit 0** and clean-checkout **PASS** at `cf04954` (2026-12-29; fresh clone, full pipeline exit 0, tree clean); declared limitations: A2-prep/A3 deferrals (MVX-0059/0060), native gates `NQ-03b`/`NQ-07`/`NQ-08` open, production dispatch gates `false`, formal F1 sign-off pending ([ADR-053](adr/ADR-053.md)).

Dependency: Phase 4 exit gate — **satisfied**.

## Phase 6 — AI
Status: **COMPLETE for the offline scope** (2027-01-01, [ADR-060](adr/ADR-060.md); [exit review](PHASE_06_EXIT_REVIEW.md)). Real providers are backlog (`MVX-0062`).
Scope: Provider adapters, context, tools, diff approval.

Exit gate: Permission and privacy tests.

Dependency: Phase 5 exit gate.

## Phase 7 — Ecosystem
Scope: Packages, extensions, CLI, installer, optional Hub design.

Status: **PLAN APPROVED — IMPLEMENTATION NOT STARTED** (2027-01-01, [PHASE_07_PLAN.md](PHASE_07_PLAN.md)).

Exit gate: Signed package and upgrade tests.

Dependency: Phase 6 exit gate.

## Phase 8 — Release
Scope: Security, performance, accessibility, compatibility and signing.

Exit gate: Approved release gate, including separately licensed qualification of every advertised Primary build and its enabled capabilities.

Dependency: Phase 7 exit gate.

Illustrative 12–18+ months for broad maturity; re-estimate after feasibility. Hub, licensing, teams, sync and remote workers are post-core expansion.
