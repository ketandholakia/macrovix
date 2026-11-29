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
Status: **PLANNING.** See the [implementation plan](PHASE_02_PLAN.md).
Scope: Workbench, project files, Monaco, API browser, native macro and C# run.

Exit gate: End-to-end authorized run.

Dependency: Phase 1 exit gate is satisfied; implementation awaits plan review.

## Phase 3 — Language tools
Scope: VBA parser/LSP, metadata, inspector, Git and tests.

Exit gate: Version-aware diagnostics and completion.

Dependency: Phase 2 exit gate.

## Phase 4 — Visual tools
Scope: Form IR/runtime, graph editor/interpreter.

Exit gate: Validated visual automation.

Dependency: Phase 3 exit gate.

## Phase 5 — Professional runtimes
Scope: Python/VB.NET/JS, DAP, batch, verified GMS.

Exit gate: Runtime and debugger qualification.

Dependency: Phase 4 exit gate.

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
