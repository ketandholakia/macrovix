# MacroVix specification bundle

Official repository: <https://github.com/ketandholakia/macrovix.git> (`origin`, branch `main`).

Phases 0–4 are COMPLETE ([ADR-031](docs/adr/ADR-031.md), [ADR-034](docs/adr/ADR-034.md), [ADR-036](docs/adr/ADR-036.md), [ADR-039](docs/adr/ADR-039.md), [ADR-040](docs/adr/ADR-040.md)). Phase 5 (Professional runtimes and debugging) is in **PLANNING**. Start with [AGENTS.md](AGENTS.md), the [architecture](docs/ARCHITECTURE.md), and the [roadmap](docs/ROADMAP.md). Native evidence is scoped to the [Phase 0 baseline](docs/adr/ADR-031.md).

Phase 0: [progress](docs/PROGRESS.md), [approved plan and conditions](docs/PHASE_00_PLAN.md), [checklist](docs/PHASE_00_CHECKLIST.md), and [evidence](docs/PHASE_00_EVIDENCE.md).

Phase 1: [plan](docs/PHASE_01_PLAN.md), [checklist](docs/PHASE_01_CHECKLIST.md), [evidence](docs/PHASE_01_EVIDENCE.md), and the [exit review](docs/PHASE_01_EXIT_REVIEW.md). On the approved Windows toolchain, run `pwsh -NoProfile -File scripts/doctor.ps1` to check prerequisites and `pwsh -NoProfile -File scripts/verify.ps1` for the locked workspace and offline/mock integration checks. Neither script activates CorelDRAW.

## Index
- [ AI_AGENT_SPEC ](docs/AI_AGENT_SPEC.md)
- [ ARCHITECTURE ](docs/ARCHITECTURE.md)
- [ BACKLOG ](docs/BACKLOG.md)
- [ BUILD_AND_RELEASE ](docs/BUILD_AND_RELEASE.md)
- [ COMPATIBILITY_MATRIX ](docs/COMPATIBILITY_MATRIX.md)
- [ COREL_BRIDGE_SPEC ](docs/COREL_BRIDGE_SPEC.md)
- [ DATABASE_SCHEMA ](docs/DATABASE_SCHEMA.md)
- [ DEBUGGER_SPEC ](docs/DEBUGGER_SPEC.md)
- [ DEFINITION_OF_DONE ](docs/DEFINITION_OF_DONE.md)
- [ EXECUTION_ENGINE ](docs/EXECUTION_ENGINE.md)
- [ EXTENSION_SDK ](docs/EXTENSION_SDK.md)
- [ FEASIBILITY_REPORT ](docs/FEASIBILITY_REPORT.md)
- [ FORM_DESIGNER ](docs/FORM_DESIGNER.md)
- [ IPC_PROTOCOL ](docs/IPC_PROTOCOL.md)
- [ PACKAGE_FORMAT ](docs/PACKAGE_FORMAT.md)
- [ PRD ](docs/PRD.md)
- [ PROJECT_FORMAT ](docs/PROJECT_FORMAT.md)
- [ ROADMAP ](docs/ROADMAP.md)
- [ SECURITY_MODEL ](docs/SECURITY_MODEL.md)
- [ SRS ](docs/SRS.md)
- [ TECH_STACK ](docs/TECH_STACK.md)
- [ TEST_STRATEGY ](docs/TEST_STRATEGY.md)
- [ UI_UX_SPEC ](docs/UI_UX_SPEC.md)
- [ VBA_LANGUAGE_SERVER ](docs/VBA_LANGUAGE_SERVER.md)
- [ WORKFLOW_ENGINE ](docs/WORKFLOW_ENGINE.md)
- [Repository structure](REPOSITORY_STRUCTURE.md)

The original list of 26 documents includes AGENTS.md; this repository places it at the root. See the evidence logs for implemented contracts, actual validation, and native capability limits.
