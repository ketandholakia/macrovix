# Phase 5 — Professional runtimes and debugging checklist

Status: **IN PROGRESS — NOT COMPLETE**. Stages A–E have prior restricted-runtime qualification evidence; F1-R3 recovery (`0012`), F1-R4 crash/restart qualification, and F1-R5 Job Object watchdog quiescence (`0013`, `macrovix-job-watchdog.exe`, [ADR-046](adr/ADR-046.md)) are implemented and tested in the coding-agent environment (NOT SIGNED OFF). F2 dispatch remains disabled; F2-R1 live netcoredbg host qualification **PASSED** 33/33 (2026-12-29, [F2-R1](PHASE_05_F2R1_DEBUG_QUALIFICATION.md), [ADR-048](adr/ADR-048.md) recovery command); F2/F3 durable persistence (`0014`, `0015_debug_process_witnesses.sql` with `--purpose debug` watchdog evidence and cross-restart recovery resolution, [ADR-047](adr/ADR-047.md) accepted) is implemented and tested in the coding-agent environment. Active production ACL is exactly **48** ([ADR-045](adr/ADR-045.md), [ADR-046](adr/ADR-046.md), [ADR-048](adr/ADR-048.md)), main-window only; ACL membership is not dispatch authorization. Native gates `NQ-03b`, `NQ-07`, `NQ-08`, host NTFS hard-link / CDP acceptance, and final desktop verification remain open; the exact-final-commit clean-checkout verification **passed** at `04f69d2` (2026-12-28, [F1-R7 §5](PHASE_05_F1R7_PACKAGED_QUALIFICATION.md)). ADR-044 is proposed/unapproved.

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
- [ ] T5-05 Brokered `.NET` / `Python` / `JS` host-neutral worker adapters (restricted Stages B–E implemented with prior evidence; F1 final verification and remaining original runtime/debugger scope are open; see [completion matrix](PHASE_05_COMPLETION_MATRIX.md)).
- [x] T5-06 Batch execution engine (explicit file set, collision policy, per-item results).
- [x] T5-07 Studio Run, Batch & Debug UI panels + Monaco error/stack navigation (`apps/studio/src/execution/`).
- [ ] T5-08 Native qualification (`MVX-0035`..`0038`, `0043`, `0045`; **stopped — awaiting [PHASE_05_T5_08_NATIVE_QUALIFICATION_PROPOSAL.md](PHASE_05_T5_08_NATIVE_QUALIFICATION_PROPOSAL.md) approval**).
- [ ] T5-09 Tauri commands & permission-diff gate (47 active main-window permissions per [ADR-045](adr/ADR-045.md); F1 + F1-R3 recovery commands enabled, F2/F3 fail closed, native commands inactive; original full scope remains incomplete).
- [x] T5-10 Real-window desktop acceptance extension (operator passed `stage-f1-csharp-build-acceptance.mjs` **21/21** and `stage-f1-recovery-acceptance.mjs` **16/16** with exit code 0 on the Windows host; packaged host E2E passed 2026-12-28 on the build host &mdash; [F1-R7](PHASE_05_F1R7_PACKAGED_QUALIFICATION.md): self-test 8/8, release-acceptance 37/37, negative-watchdog 17/17, monitor evidence, real-data backup/restore; exact-commit clean-checkout verification passed at `04f69d2` the same day. F1 machine gates are all green; formal F1 sign-off remains with the operator; see [F1-C closure evidence](PHASE_05_F1C_CLOSURE_EVIDENCE.md)).
- [x] T5-11 Full regression, interactive `verify.ps1`, and fresh-clone verification (2026-12-28: interactive `verify.ps1` **exit 0** &mdash; workspace 373 passed / 0 failed / 12 ignored, IPC 10/0; packaged host E2E **PASS**; exact-commit clean-checkout `clean-checkout-verify.ps1` at `04f69d2` **exit 0** after three fresh-clone gap fixes &mdash; [F1-R7 §5](PHASE_05_F1R7_PACKAGED_QUALIFICATION.md)).
- [ ] T5-12 Phase 5 exit review and closure ADR.
