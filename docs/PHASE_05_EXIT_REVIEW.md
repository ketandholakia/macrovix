# Phase 5 — Exit review

Status: **FINAL — Phase 5 COMPLETE within the accepted Option B restricted external-runtime scope** (accepted 2026-12-29, [ADR-053](adr/ADR-053.md); Option B scope per [ADR-044](adr/ADR-044.md)); **GO FOR PHASE 6 PLANNING.** Phase 6 implementation has not started.

Final qualified Phase 5 commit: `cf049541dbd1ebe879d416d251d864fa7b602c60`.

## Scope delivered (`T5-01`..`T5-12`)

- **Contracts & codegen (`T5-01`)**: `contracts/execution.schema.json` and `contracts/debug.schema.json` with `tools/codegen/execution.mjs` generating TS/Rust/C# fixtures under drift checks.
- **Execution core (`T5-02`–`T5-04`)**: `crates/execution-manager` state machine, limits, `UNKNOWN` recovery, mock runtime, deterministic mock DAP, and the workflow-to-runtime dispatch bridge (preview, confirmation, no auto-retry on uncertain mutation).
- **External workers (Stages A–E)**: Mock (21/21), synthetic .NET 10.0.15 + Node v26.13.1 (23/23, re-pinned per [ADR-052](adr/ADR-052.md)), controlled Node.js ESM-closure workspace scripts (22/22), prebuilt .NET closure (12/12), and Python 3.13.16 stdlib-closure workers (22/22) — all under Job Object containment with handle-locked immutable staging and single-use authoritative previews.
- **Controlled builds (Stage F1 / F1-R8)**: `CSHARP_WORKSPACE_BUILD_ENABLED` offline C# and VB.NET workspace builds with staged SDK projects, lifecycle denials/diagnostics, and the verified Job Object watchdog recovery chain (`0012`–`0013`, `macrovix-job-watchdog.exe`, `build_workspace_status`/`build_workspace_resolve_recovery`; [ADR-045](adr/ADR-045.md)/[ADR-046](adr/ADR-046.md); VB.NET partition per [ADR-051](adr/ADR-051.md)).
- **External debugger (F2-R1)**: hardened netcoredbg handler with containment, path verification, bounded DAP deadlines, startup reconciliation, and F1-parity watchdog dispatch (`0015`, `debug_external_resolve_recovery`, [ADR-047](adr/ADR-047.md)/[ADR-048](adr/ADR-048.md)); live host qualification **33/33** (real window, `netcoredbg 3.2.0-1092`).
- **External batch (F3)**: mixed-runtime batch with per-item previews, durable `0014` persistence, and the recovery chain (`execution_resolve_recovery` 26/26, `batch_external_resolve_recovery` 31/31; [ADR-049](adr/ADR-049.md)/[ADR-050](adr/ADR-050.md)).
- **Studio UI (`T5-07`)**: Run, Batch, Debug, and Build panels with Monaco error/stack navigation and recovery workflows.
- **Command layer & ACL (`T5-09`)**: active main-window ACL exactly **50** entries; recovery resolution commands enabled deliberately independent of the disabled dispatch flags; F2/F3 production dispatch fail closed.
- **Native scope (`T5-08`)**: not executed — stopped pending the proposal gate, then accepted as a declared limitation under [ADR-044](adr/ADR-044.md) Option B (native gates `NQ-03b`/`NQ-07`/`NQ-08` preserved; `execute_native`/`gms_inspect` disabled).
- **Worker determinism ([ADR-052](adr/ADR-052.md))**: synthetic-worker fixture made commit-independent (`IncludeSourceRevisionInInformationalVersion=false`) and re-pinned to `8880F240…` after root-causing the F3-R1-era pin drift (git commit-SHA embedding in the SDK build); Stage B re-qualified 23/23 in a real window.

## Declared limitations (accepted with closure)

1. **A2-prep** — debugpy live-qualification preparation deferred ([MVX-0059](BACKLOG.md)); `DEBUGPY_DEBUGGER_ENABLED = false`.
2. **A3** — Node `--inspect` debugger adapter deferred ([MVX-0060](BACKLOG.md)).
3. **Native gates** — `NQ-03b` (GMS `RPC_E_SERVERFAULT` `UNKNOWN`), `NQ-07` (native execution), `NQ-08` (native debugger handoff) remain open and mandatory for any full native claim; `execute_native`/`gms_inspect` disabled; the legacy `vba-native` runtime stays `unsupported`.
4. **Production dispatch gates** — `EXTERNAL_BATCH_ENABLED`, `NETCOREDBG_DEBUGGER_ENABLED`, `DEBUGPY_DEBUGGER_ENABLED`, `EXTERNAL_DEBUGGER_ENABLED` all remain `false`; activation is a separate operator decision ([ADR-048](adr/ADR-048.md)/[ADR-050](adr/ADR-050.md) authorize the recovery commands only).
5. **Formal F1 sign-off** — remains with the operator (recorded decision; machine gates all green).
6. **Naming debt** — `csharp_build.rs`/`CSharpBuild*` naming serves both C# and VB.NET ([ADR-051](adr/ADR-051.md)).

## Verification evidence

| Scope | Result |
|---|---|
| Stage A mock execution/DAP/batch | `execution-acceptance.mjs` **21/21**; `execution_tests` 7/7 |
| Stage B synthetic workers | `stage-b-external-acceptance.mjs` **23/23** (re-qualified post re-pin); `external_worker_tests` 6/6; `durable_runtime_integration` 1/1 |
| Stage C Node.js workspace scripts | `stage-c-workspace-acceptance.mjs` **22/22** |
| Stage D prebuilt .NET | `stage-d-dotnet-acceptance.mjs` **12/12** |
| Stage E Python workspace | `stage-e-python-acceptance.mjs` **22/22** |
| Stage F1 C# build + recovery | `stage-f1-csharp-build-acceptance.mjs` **21/21**; `stage-f1-recovery-acceptance.mjs` **16/16** |
| Stage F1-R8 VB.NET build | `stage-f1-vb-build-acceptance.mjs` **20/20** ([F1-R8](PHASE_05_F1R8_VB_BUILD_QUALIFICATION.md)) |
| F2-R1 netcoredbg live | `stage-f2-netcoredbg-acceptance.mjs` **33/33** ([F2-R1](PHASE_05_F2R1_DEBUG_QUALIFICATION.md)) |
| F3-R0 execution recovery | `stage-f3-execution-recovery-acceptance.mjs` **26/26** ([F3-R0](PHASE_05_F3R0_EXECUTION_RECOVERY_QUALIFICATION.md)) |
| F3-R1 batch recovery | `stage-f3-external-batch-acceptance.mjs` **31/31** ([F3-R1](PHASE_05_F3R1_BATCH_QUALIFICATION.md)) |
| Packaged release (F1-R7) | self-test 8/8, release-acceptance 37/37, negative-watchdog 17/17, real-data backup/restore; archive `CFF475E8…` ([F1-R7](PHASE_05_F1R7_PACKAGED_QUALIFICATION.md)) |

## T5-11 final verification (2026-12-29, at `cf04954`)

- Interactive `scripts/verify.ps1` **exit 0** — doctor (pinned Node 26.13.1, dotnet 10.0.404, Build Tools 17.14.45), frontend typecheck/tests, contract drift checks, .NET build/tests, packaged-style build, smokes, fmt/clippy (`-D warnings`), full workspace suite green (studio bin **61/61**, workbench **155 passed / 1 ignored**, `csharp_build_feasibility_tests` **4/4** in-suite on the previously load-sensitive budget, IPC transport **10/0** filtered), tree clean.
- Clean-checkout verification at the same commit: **PASS** (fresh clone, doctor + full pipeline exit 0, tree clean). Executed as a local clone with the identical procedure (fresh clone → detached checkout of `cf04954` → doctor + full pipeline → clean-tree assertion) because the push remains deferred; `scripts/clean-checkout-verify.ps1` itself is unchanged.
- The F3-R1-era synthetic-worker pin drift was resolved by [ADR-052](adr/ADR-052.md) before this run; the re-pinned artifact passed the full pipeline.

## Backlog and handoff

- `MVX-0018` (Python/VB.NET/JS), `MVX-0019` (DAP), `MVX-0020` (batch): complete within the delivered scope (gates remain `false`).
- `MVX-0021` (verified GMS): complete within the delivered scope — T5-08 not executed; verified GMS remains disabled under Option B; deferred native qualification items unchanged.
- New accepted deferrals: `MVX-0059` (A2-prep), `MVX-0060` (A3).

## Phase 6 dependency

Phase 5 exit gate is **satisfied for the delivered scope** (accepted Option B). Phase 6 (AI: provider adapters, context, tools, diff approval) planning is authorized per [ADR-053](adr/ADR-053.md); Phase 6 implementation is not started and requires separate authorization. Its exit gate (permission and privacy tests) is unchanged.
