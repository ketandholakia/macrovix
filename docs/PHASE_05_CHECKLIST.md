# Phase 5 — Professional runtimes and debugging checklist

Status: **IN PROGRESS** (`T5-01`, `T5-02`, `T5-03`, `T5-04`, `T5-06`, `T5-07` offline/mock complete; stopped at `T5-05`, `T5-08`, and `T5-09` approval gates). Active production ACL remains **33**.

## Planning deliverables

- [x] Read `prompts/phase-05.md`, `EXECUTION_ENGINE.md`, `DEBUGGER_SPEC.md`, `COREL_BRIDGE_SPEC.md`, `COMPATIBILITY_MATRIX.md`, `contracts/execution.schema.json`, and Phase 0–4 closure records.
- [x] Record formal Phase 4 closure ([ADR-040](adr/ADR-040.md), [PHASE_04_EXIT_REVIEW.md](PHASE_04_EXIT_REVIEW.md)).
- [x] Prepare dependency-ordered Phase 5 plan (`T5-01`..`T5-12`), capability tiers, threat model, and approval gates.
- [x] Operator approval of `PHASE_05_PLAN.md` (`T5-01`..`T5-04`, `T5-06`, `T5-07` offline/mock authorized).

## Implementation tasks

- [x] T5-01 Execution & DAP protocol contracts (`contracts/execution.schema.json`, `contracts/runtime.schema.json`, `tools/codegen/execution.mjs`, TS/Rust/C# fixtures).
- [x] T5-02 `crates/execution-manager` core state machine, `RuntimeProvider`, limits, and `UNKNOWN` recovery.
- [x] T5-03 Mock runtime & deterministic mock DAP adapter.
- [x] T5-04 Workflow-to-Runtime dispatch bridge (preview, confirmation, no auto-retry on uncertain mutation).
- [ ] T5-05 Brokered `.NET` / `Python` / `JS` host-neutral worker adapters (**stopped — awaiting [PHASE_05_T5_05_EXTERNAL_RUNTIME_PROPOSAL.md](PHASE_05_T5_05_EXTERNAL_RUNTIME_PROPOSAL.md) approval**).
- [x] T5-06 Batch execution engine (explicit file set, collision policy, per-item results).
- [x] T5-07 Studio Run, Batch & Debug UI panels + Monaco error/stack navigation (`apps/studio/src/execution/`).
- [ ] T5-08 Native qualification (`MVX-0035`..`0038`, `0043`, `0045`; **stopped — awaiting [PHASE_05_T5_08_NATIVE_QUALIFICATION_PROPOSAL.md](PHASE_05_T5_08_NATIVE_QUALIFICATION_PROPOSAL.md) approval**).
- [ ] T5-09 Proposed Tauri commands & permission-diff gate (**stopped — awaiting [PHASE_05_T5_09_PERMISSION_PROPOSAL.md](PHASE_05_T5_09_PERMISSION_PROPOSAL.md) approval**; ACL remains **33**).
- [ ] T5-10 Real-window desktop acceptance extension.
- [ ] T5-11 Full regression, interactive `verify.ps1`, and fresh-clone verification.
- [ ] T5-12 Phase 5 exit review and closure ADR.
