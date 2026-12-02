# Phase 4 — Visual forms and workflows checklist

Status: **PLANNING** (awaiting operator approval of [PHASE_04_PLAN.md](PHASE_04_PLAN.md)). Phase 4 implementation has not started.

## Planning deliverables

- [x] Read `prompts/phase-04.md`, `FORM_DESIGNER.md`, `WORKFLOW_ENGINE.md`, `contracts/form.schema.json`, `contracts/workflow.schema.json`, and existing Phase 0–3 implementation.
- [x] Record formal Phase 3 closure ([ADR-039](adr/ADR-039.md), [PHASE_03_EXIT_REVIEW.md](PHASE_03_EXIT_REVIEW.md)) and agent handover ([SESSION_HANDOFF.md](SESSION_HANDOFF.md)).
- [x] Prepare dependency-ordered Phase 4 plan (`T4-01`..`T4-12`), threat model, architecture impact, and approval gates.
- [ ] Operator approval of `PHASE_04_PLAN.md` (implementation gate).

## Implementation tasks (not started)

- [ ] T4-01 Form & Workflow IR schemas, codegen (`tools/codegen/visual.mjs`), and TS/Rust/C# fixtures.
- [ ] T4-02 Rust Form IR validator, resource limits, and `ProjectService` persistence.
- [ ] T4-03 Visual Form Designer canvas, toolbox, selection, resize, snap-to-grid, and undo/redo.
- [ ] T4-04 Property Inspector, hierarchy/outline, z-order, tab order, and keyboard accessibility.
- [ ] T4-05 Isolated Form Preview & typed event binding (Phase 3 `WorkspaceIndex` resolution).
- [ ] T4-06 Rust Workflow IR validator, cycle/port/loop-bound checks, and `crates/workflow-engine`.
- [ ] T4-07 Visual Workflow Graph Designer (nodes, ports, edges, config inspector, undo/redo).
- [ ] T4-08 Bounded Workflow Interpreter (deterministic mock simulation, cancellation, redacted traces).
- [ ] T4-09 Typed Action Recording model & mock-to-workflow normalization.
- [ ] T4-10 Proposed Tauri commands & permission-diff gate (**requires separate operator ACL approval**).
- [ ] T4-11 Real-window desktop acceptance extension.
- [ ] T4-12 Full regression, fresh-clone verification, and Phase 4 exit review.
