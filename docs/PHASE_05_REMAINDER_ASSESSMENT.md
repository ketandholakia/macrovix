# Phase 5 — Remainder Assessment (post F3-R1)

Status: **Decided (2026-12-29, operator gate closed).** Decisions: Path 1; A1/F1-R8 completed (`6305afe`, `86c7df5`, `83990b1`); ADR-044 Option B accepted; A2-prep/A3 deferred as declared limitations (T5-12 + backlog); production dispatch gates remain `false`; formal F1 sign-off remains pending. Assessment as of 2026-12-29, after Slice F3-R1 (commits `aa390af`, `695eee2`, `0b7fe40`, `cc823b7`; main-window ACL exactly 50 per [ADR-050](adr/ADR-050.md)). This doc inventories the authoritative Phase 5 scope against delivered state, classifies what remains, and lays out the concrete paths to the T5-12 exit review. It preserves — does not modify — [ADR-044](adr/ADR-044.md) (proposed Option B) and the native gates of [ADR-041](adr/ADR-041.md)/[ADR-042](adr/ADR-042.md).

## 1. Authoritative scope vs delivered state

Authoritative scope ([prompts/phase-05.md](../prompts/phase-05.md)): `Python/VB.NET/JS, DAP, batch, verified GMS`; acceptance = runtime and debugger qualification.

| Scope item | Delivered state | Evidence |
|---|---|---|
| **JavaScript** | Qualified and **enabled** (restricted Stage C workspace `.mjs` execution) | [ADR-043](adr/ADR-043.md), `stage-c-workspace-acceptance` 22/22 |
| **Python** | Qualified and **enabled** (restricted Python `3.13.16`, `PYTHON_WORKSPACE_EXECUTION_ENABLED = true`) | [PHASE_05_EVIDENCE.md](PHASE_05_EVIDENCE.md), `stage-e-python-acceptance` 22/22 |
| **.NET (C#)** | Qualified and **enabled**: Stage D prebuilt workspace assemblies, synthetic worker, F1 controlled C# build (`CSHARP_WORKSPACE_BUILD_ENABLED = true`, not signed off) | [PHASE_05_F1R7_PACKAGED_QUALIFICATION.md](PHASE_05_F1R7_PACKAGED_QUALIFICATION.md) |
| **VB.NET** | **Runtime execution already covered** — the Stage D prebuilt path runs any CLR assembly regardless of source language (a VB.NET-compiled DLL dispatches today). **Not delivered:** `.vb` sources in the F1 controlled build path (`normalize_cs_rel_path` refuses non-`.cs` — `runtime_consent.rs:2038`) and `.vb` editor affordances. | — |
| **DAP** | Mock DAP qualified; **netcoredbg F2-R1 live-qualified 33/33** (`NETCOREDBG_DEBUGGER_ENABLED = false`); **debugpy implemented + offline-qualified** (`DEBUGPY_DEBUGGER_ENABLED = false`, no live qualification); **Node `--inspect` adapter not implemented** (no code path exists) | [PHASE_05_F2R1_DEBUG_QUALIFICATION.md](PHASE_05_F2R1_DEBUG_QUALIFICATION.md) |
| **Batch** | Hardened ([ADR-047](adr/ADR-047.md)) with the full recovery chain live-qualified (F3-R0 **26/26**, F3-R1 **31/31**); production dispatch `EXTERNAL_BATCH_ENABLED = false` | [F3-R0](PHASE_05_F3R0_EXECUTION_RECOVERY_QUALIFICATION.md) / [F3-R1](PHASE_05_F3R1_BATCH_QUALIFICATION.md) |
| **Verified GMS** | **Not started as production capability.** T5-08 proposal ready and stopped awaiting approval; `NQ-03b` `UNKNOWN` (operator recovery reconciliation pending — scratch `.gms` + `nq03b-recovery-marker.json` preserved), `NQ-07`/`NQ-08` blocked; zero CorelDRAW COM contact since. | [PHASE_05_T5_08_NATIVE_QUALIFICATION_PROPOSAL.md](PHASE_05_T5_08_NATIVE_QUALIFICATION_PROPOSAL.md) |

**Phase 5 acceptance reading:** under a restricted external-runtime scope (ADR-044 Option B), the acceptance criterion — runtime and debugger qualification — is **satisfied for the delivered scope** (runtimes: Stage B/D/E + batch recovery; debugger: F2-R1). Under the original full scope, it is not: native runtime/debugger qualification remains unproven.

## 2. Remaining work, classified

### A. Offline engineering (achievable in this environment; each needs only slice-level commit approval)

| # | Item | Size | Notes |
|---|---|---|---|
| A1 | **VB.NET controlled build**: extend the F1 build path to accept `.vb` sources (normalizer variant, generated-project language handling — the generated project already emits generic `<Compile Include>` items; refuse mixed `.cs`+`.vb` sets), tests, harness extension | Small–medium | The single remaining runtime-language gap that is genuinely offline. Execution of the built assembly reuses the qualified Stage D path. |
| A2 | **debugpy live qualification prep**: hash-pin the wheel (`--require-hashes`, isolated venv), install/verify scripts, then the F2-R1-style live harness | Small–medium | Adapter code already exists and passes offline tests; live qualification needs the supply-chain approval below (B2) before the wheel is installed. |
| A3 | **Node `--inspect` DAP adapter**: new adapter (loopback-only `--inspect=127.0.0.1:0`), command wiring, ACL entry, harness | Medium | The only entirely unimplemented debugger path in Phase 5's tier table. |

### B. Operator decisions (no engineering prerequisite; each separately recorded)

| # | Decision | Options | Notes |
|---|---|---|---|
| B1 | **ADR-044 (Option B restricted external-runtime release)** | Approve / reject / amend | Gate for T5-12. Under Option B the exit review declares the restricted milestone with explicit native-gate preservation. |
| B2 | **Supply-chain approvals for bundling/pinning** (`netcoredbg` already qualified & installed; `debugpy` wheel) | Per-adapter | Required before A2's live qualification and any production enablement. |
| B3 | **Production dispatch enablements** (each separate): `NETCOREDBG_DEBUGGER_ENABLED` (evidence exists), `EXTERNAL_BATCH_ENABLED` (evidence exists), `DEBUGPY_DEBUGGER_ENABLED` (needs A2 first), `EXTERNAL_DEBUGGER_ENABLED` | Enable per gate / keep false | All remain `false` at HEAD. ACL membership is not dispatch authorization. |
| B4 | **Formal F1 sign-off** | Sign off / keep pending | Machine gates all green (`verify.ps1` exit 0, packaged host E2E, clean checkout at `04f69d2`); operator review pending. |
| B5 | **Release scope** (Option A: hold Phase 5 open until native qualification; Option B: restricted external-runtime release) | A / B | This is B1's substance; listed separately because it determines T5-12's shape. |

### C. Native-gated (requires interactive desktop CorelDRAW + separate operator authorization; cannot be executed from this environment)

| # | Item | Notes |
|---|---|---|
| C1 | **NQ-03b recovery reconciliation** | Operator must reconcile the retained `UNKNOWN` outcome by inspection (scratch `MacroVixPhase00Lab.gms` digest-unchanged + recovery marker preserved). Until then, no new native mutation dispatch is permitted. |
| C2 | **T5-08 interactive VBE qualification** (`MVX-0035`..`0038`, `0043`) | Proposed procedure requires an operator-launched interactive CorelDRAW `23.5.0.506` session and an STA PowerShell run of `Invoke-InteractiveNq03Diagnostic.ps1`. |
| C3 | **NQ-07 / NQ-08** (verified native macro execution, native batch) | Gated behind C1/C2 plus `execute_native` grant authorization; `UNKNOWN` halts without auto-retry. |

## 3. Paths to T5-12 (exit review)

- **Path 1 — finish offline engineering first (recommended if A1 is in scope):** complete A1 (and optionally A2-prep), re-run the full verification ledger, then take decisions B1/B5 and write the exit review under Option B with A3 and the native gates recorded as explicit declared limitations (backlog `MVX-0019`/`MVX-0021` updated). Rationale: A1 is small, closes the last runtime-language gap, and removes the only "implemented elsewhere but not here" asymmetry in the runtime tier.
- **Path 2 — exit now with declared limitations:** take decisions B1/B5, record A1/A3 as limitations in the T5-12 exit review and [BACKLOG.md](BACKLOG.md), run T5-11 (`verify.ps1` + clean checkout re-run against the final commit), close Phase 5 under Option B. Native gates stay open either way.

Both paths require a final T5-11 regression pass (`verify.ps1` exit 0 + fresh-clone clean-checkout) on the final commit before the exit review is signed.

## 4. Recommendation

1. Approve **Path 1** scope: implement A1 (VB.NET controlled build) as the next vertical slice; treat A2-prep/A3 as post-exit Phase 6+ or explicitly deferred work per the operator's B-decisions.
2. Keep all four production dispatch gates `false`; each enablement is a separate operator decision with its own evidence review (B3).
3. Do not mark `NQ-03b`/`NQ-07`/`NQ-08` complete; preserve them as mandatory gates for full native claims (ADR-041/042), with C1 as the pending operator reconciliation action.
4. Then run T5-11 on the final commit and proceed to T5-12 under the approved option.

## 5. Operator decision checklist (ordered)

1. Choose Path 1 or Path 2 (§3).
2. Decide ADR-044 (Option B as proposed, amend, or reject).
3. If Path 1: authorize the A1 slice (VB.NET controlled build). If Path 2: skip to 4.
4. Approve or defer A2-prep / A3 with the supply-chain decision (B2).
5. Schedule the interactive native track when ready (C1 first — NQ-03b recovery reconciliation — then C2).
6. Formal F1 sign-off (B4) at the operator's convenience; it is independent of the exit path.
