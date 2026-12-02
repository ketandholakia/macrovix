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
Status: **PLANNING** (authorized 2026-12-02; implementation not started). See [PHASE_05_PLAN.md](PHASE_05_PLAN.md).
Scope: Python/VB.NET/JS, DAP, batch, verified GMS.

Exit gate: Runtime and debugger qualification.

Dependency: Phase 4 exit gate — **satisfied**.

## Phase 6 — AI
Scope: Provider adapters, context, tools, diff approval.

Exit gate: Permission and privacy tests.

Dependency: Phase 5 exit gate.

## Phase 7 — Ecosystem
Scope: Packages, extensions, CLI, installer, optional Hub design.

Exit gate: Signed package and upgrade tests.

Dependency: Phase 6 exit gate.

## Phase 8 — Release
Scope: Security, performance, accessibility, compatibility and signing.

Exit gate: Approved release gate, including separately licensed qualification of every advertised Primary build and its enabled capabilities.

Dependency: Phase 7 exit gate.

Illustrative 12–18+ months for broad maturity; re-estimate after feasibility. Hub, licensing, teams, sync and remote workers are post-core expansion.
