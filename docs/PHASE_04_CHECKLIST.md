# Phase 4 — Visual forms and workflows checklist

Status: **IN PROGRESS** (`T4-01`..`T4-09` complete; stopped at the `T4-10` production permission review gate). Active production ACL remains **29**.

## Planning deliverables

- [x] Read `prompts/phase-04.md`, `FORM_DESIGNER.md`, `WORKFLOW_ENGINE.md`, `contracts/form.schema.json`, `contracts/workflow.schema.json`, and existing Phase 0–3 implementation.
- [x] Record formal Phase 3 closure ([ADR-039](adr/ADR-039.md), [PHASE_03_EXIT_REVIEW.md](PHASE_03_EXIT_REVIEW.md)) and agent handover ([SESSION_HANDOFF.md](SESSION_HANDOFF.md)).
- [x] Prepare dependency-ordered Phase 4 plan (`T4-01`..`T4-12`), threat model, architecture impact, and approval gates.
- [x] Operator approval of `PHASE_04_PLAN.md` (`T4-01`..`T4-09` authorized).

## Implementation tasks

- [x] T4-01 Form & Workflow IR schemas, codegen (`tools/codegen/visual.mjs`), and TS/Rust/C# fixtures.
- [x] T4-02 Rust Form IR validator, resource limits, and `ProjectService` persistence integration (`crates/workbench/src/forms.rs`).
- [x] T4-03 Visual Form Designer canvas, toolbox, selection, resize, snap-to-grid, and undo/redo (`apps/studio/src/form-designer/`).
- [x] T4-04 Property Inspector, hierarchy/outline, z-order, tab order, and keyboard accessibility.
- [x] T4-05 Isolated Form Preview & typed event binding (allowlisted React controls + Phase 3 `WorkspaceIndex` resolution).
- [x] T4-06 Rust Workflow IR validator, cycle/port/loop-bound checks, and `crates/workflow-engine`.
- [x] T4-07 Visual Workflow Graph Designer (`apps/studio/src/workflow-designer/`).
- [x] T4-08 Bounded Workflow Interpreter (deterministic mock simulation, cancellation, redacted traces).
- [x] T4-09 Typed Action Recording model & mock-to-workflow normalization.
- [ ] T4-10 Proposed Tauri commands & permission-diff gate (**stopped — awaiting separate operator ACL approval**; see [PHASE_04_T4_10_PERMISSION_PROPOSAL.md](PHASE_04_T4_10_PERMISSION_PROPOSAL.md)).
- [ ] T4-11 Real-window desktop acceptance extension.
- [ ] T4-12 Full regression, fresh-clone verification, and Phase 4 exit review.
