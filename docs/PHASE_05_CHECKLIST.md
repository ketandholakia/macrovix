# Phase 5 — Professional runtimes and debugging checklist

Status: **PLANNING** (awaiting operator approval of [PHASE_05_PLAN.md](PHASE_05_PLAN.md)). Phase 5 implementation has not started.

## Planning deliverables

- [x] Read `prompts/phase-05.md`, `EXECUTION_ENGINE.md`, `DEBUGGER_SPEC.md`, `COREL_BRIDGE_SPEC.md`, `COMPATIBILITY_MATRIX.md`, `contracts/execution.schema.json`, and Phase 0–4 closure records.
- [x] Record formal Phase 4 closure ([ADR-040](adr/ADR-040.md), [PHASE_04_EXIT_REVIEW.md](PHASE_04_EXIT_REVIEW.md)).
- [x] Prepare dependency-ordered Phase 5 plan (`T5-01`..`T5-12`), capability tiers, threat model, and approval gates.
- [ ] Operator approval of `PHASE_05_PLAN.md` (implementation gate).

## Implementation tasks (not started)

- [ ] T5-01 Execution & DAP protocol contracts (`contracts/execution.schema.json`, `contracts/debug.schema.json`, codegen, fixtures).
- [ ] T5-02 `crates/execution-manager` core state machine, `RuntimeProvider`, limits, and `UNKNOWN` recovery.
- [ ] T5-03 Mock runtime & deterministic mock DAP adapter.
- [ ] T5-04 Workflow-to-Runtime dispatch bridge (preview, confirmation, no auto-retry on uncertain mutation).
- [ ] T5-05 Brokered `.NET` / `Python` / `JS` host-neutral worker adapters (**requires adapter/dependency gate**).
- [ ] T5-06 Batch execution engine (explicit file set, collision policy, per-item results).
- [ ] T5-07 Studio Run, Batch & Debug UI panels + Monaco error/stack navigation.
- [ ] T5-08 Native qualification (`MVX-0035`..`0038`, `0043`, `0045`; **requires separate native auth**).
- [ ] T5-09 Proposed Tauri commands & permission-diff gate (**requires separate operator ACL approval**).
- [ ] T5-10 Real-window desktop acceptance extension.
- [ ] T5-11 Full regression, interactive `verify.ps1`, and fresh-clone verification.
- [ ] T5-12 Phase 5 exit review and closure ADR.
