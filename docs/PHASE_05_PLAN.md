# Phase 5 — Professional runtimes and debugging implementation plan

Status: **IN PROGRESS — original Phase 5 NOT COMPLETE**. The accepted repository state includes qualified Stage A–E restricted external-runtime behavior (exact active ACL: **45**). Stage F1 controlled C# build dispatch is enabled but qualification is incomplete. Stage F2 netcoredbg and Stage F3 external-batch dispatch are disabled pending production-path hardening and qualification. `NQ-03b` remains `UNKNOWN` with `recoveryRequired=true`; `NQ-07` and `NQ-08` remain blocked. Final exact-commit clean-checkout and operator-owned interactive desktop verification remain required.

Authoritative scope: [prompts/phase-05.md](../prompts/phase-05.md) (`Python/VB.NET/JS, DAP, batch, verified GMS`; acceptance = runtime and debugger qualification) reconciled against [EXECUTION_ENGINE.md](EXECUTION_ENGINE.md), [DEBUGGER_SPEC.md](DEBUGGER_SPEC.md), [COREL_BRIDGE_SPEC.md](COREL_BRIDGE_SPEC.md), [COMPATIBILITY_MATRIX.md](COMPATIBILITY_MATRIX.md), [SECURITY_MODEL.md](SECURITY_MODEL.md), [DATABASE_SCHEMA.md](DATABASE_SCHEMA.md), [BACKLOG.md](BACKLOG.md) (`MVX-0011`, `MVX-0018`..`MVX-0021`, `MVX-0035`..`MVX-0041`, `MVX-0043`, `MVX-0045`), [execution.schema.json](../contracts/execution.schema.json), and [artwork-target.schema.json](../contracts/artwork-target.schema.json).

## 1. Objectives and hard boundaries

Deliver brokered, capability-gated execution, debugging, batch automation, and verified GMS workflows on top of the closed Phase 0–4 platform:

1. **Runtime Abstraction (`crates/execution-manager`)**: Unified `RuntimeProvider` (`detect`, `validate`, `build`, `execute`, `cancel`, `capabilities`) with strict separation between lifecycle states (`queued`, `validating`, `awaitingApproval`, `running`, `completed`, `failed`, `cancelled`, `unknown`) and RPC outcomes (`NOT_DISPATCHED`, `SUCCEEDED`, `FAILED`, `UNKNOWN`).
2. **Offline / Mock-First Runtimes**: Deterministic mock runtime and mock DAP adapter for full lifecycle, timeout, cancellation, `UNKNOWN`-outcome, and batch verification without native CorelDRAW activation.
3. **Host-Neutral Brokered SDK Workers**: `.NET` (VB.NET/C#), `Python`, and `JavaScript` (Node) workers using brokered SDKs by default; trusted unrestricted code requires explicit operator consent.
4. **Workflow-to-Runtime Dispatch & Batch Engine**: Connects Phase 4 `crates/workflow-engine` to `ExecutionManager` via explicit preview + confirmation, per-action diagnostics, and batch collision policies.
5. **Verified GMS & Native Qualification Gates**: Any live CorelDRAW / VBA / GMS / multipage execution requires separate operator authorization and per-build qualification on the `23.5.0.506` Extended baseline (`MVX-0035`..`MVX-0038`, `MVX-0043`, `MVX-0045`).

Hard boundaries preserved throughout Phase 5:

- The current active ACL is exactly **45** entries, main-window only. ACL presence does not imply a production command is enabled; Stage F2 and F3 handlers fail closed. Preserve this exact list unless separately authorized.
- **No CorelDRAW activation, VBA execution, or GMS modification** during planning or offline/mock milestones.
- **Static API metadata (`728` types / `5,212` members) never authorizes native execution.**
- **No automatic retry of `UNKNOWN` or unconfirmed mutating native calls.**
- **No claiming programmatic VBA breakpoint/step/stack/variable control** (`VBProject.Mode` is read-only; external debuggers require verified adapter qualification).

## 2. Proposed runtime architecture

```mermaid
flowchart TD
    UI[Studio Run / Batch / Debug UI + Monaco] --> CMD[Tauri Main-Window Commands]
    CMD --> GATE[Rust Trust & Scoped Grant Gate]
    GATE --> EM[crates/execution-manager: State Machine & Limits]
    EM --> MOCK[Mock Runtime + Mock DAP Adapter]
    EM --> WFE[Phase 4 workflow-engine Dispatch]
    EM --> WORKER[Brokered SDK Workers: .NET / Python / JS]
    EM --> IPC[crates/ipc-client: Authenticated Pipe]
    IPC --> BRIDGE[MacroVix.Bridge .NET STA Dispatcher]
    EM --> DB[(SQLite execution_runs / execution_logs)]
```

- **Reuse of existing infrastructure**:
  - Uses existing `crates/ipc-client` bounded queue + deadlines + fail-closed `restart()`, `crates/security` trust + expiring/revocable grants, `crates/database` (`execution_runs`, `execution_logs`, `permission_grants`), and `MacroVix.Bridge` STA dispatcher.
  - **Cancellation vs Interruption**: Cooperative cancellation cancels `queued`/`validating`/`awaitingApproval` runs (`NOT_DISPATCHED`) or signals worker cancellation tokens; once a native COM call is dispatched, interruption cannot guarantee rollback of native side effects and leaves status `UNKNOWN` until reconciled by inspection.

## 3. Proposed debugging architecture & capability tiers

| Tier | Capabilities | Evidence / Gate |
|---|---|---|
| **1. Offline / Testable** | Run/log capture, structured execution logs, source-location error navigation, `execution_runs` persistence, DAP protocol state machine | Implemented and tested in Rust/TS without external runtimes |
| **2. Simulated Runtime** | Mock breakpoints, step over/into/out, mock call stack, mock variable inspection | Deterministic `MockDebugAdapter` in `crates/execution-manager` |
| **3. Native Debugger Handoff** | Focus/open native CorelDRAW VBE for manual inspection where supported | Requires separate native qualification; no programmatic breakpoint/step control |
| **4. Requires Native Qualification** | `MVX-0035` VBE project identity, `MVX-0036` callable discovery, `MVX-0037` GMS round-trip, `MVX-0038` GMS management, `MVX-0040` VBA debugging, `MVX-0043` multipage ownership, `MVX-0045` production native auth | Separate operator authorization per qualification batch on `23.5.0.506` |
| **5. Unsupported** | Programmatic VBA breakpoints/stepping/stack/variables via COM/VBIDE, automatic `GlobalMacros` writes, unverified Primary-tier builds | Explicitly disabled and refused in UI and Rust |

## 4. Native CorelDRAW capability boundaries (23.5.0.506 Extended)

- **Existing Phase 0/1 qualified baseline**: `installationDiscovery`, `readOnlyAttach`, `applicationMetadata`, `documentEnumeration` (Phase 1 production bridge); Phase 0 disposable one-normal-page rectangle & isolated source-verified `RunMacro` sentinel (`MACROVIX_PHASE_00_OK`).
- **Missing qualification for Phase 5**: Production `ArtworkTarget` hierarchy validation, general callable registry (`MVX-0036`), VBE-to-GMS identity proof (`MVX-0035`), scratch GMS save/reopen round-trip (`MVX-0037`), and multipage ownership (`MVX-0043`). Each requires a dedicated disposable fixture, timeout, `UNKNOWN`-outcome reconciliation, and operator approval gate before production activation.

## 5. Threat model & resource limits

- **Threats mitigated**: Unauthorized runtime execution, untrusted macro source (`Restricted` workspace blocks execution), stale/revoked/expired grants (re-evaluated in Rust at dispatch), arbitrary shell execution (fixed executable pins & sanitized env only), unsafe debugger `evaluate` (disabled or consent-gated on trusted workspaces), sensitive variable/log disclosure (redacted bounded logs), hung execution (per-run `timeoutMs` cap), COM `SERVERCALL_RETRYLATER` vs `UNKNOWN` (read-only retry only; never retry mutations), and partial batch/workflow outcomes (per-item trace + stop-on-uncertain).
- **Proposed limits**: Max `timeoutMs` `300,000` (5 min), max stdout/stderr/log lines `2,000` / `512 KiB` per run, max batch items `256`, max concurrent runs `2`, max debug frames `128` / variables `256` per scope.

## 6. Architecture impact, dependencies, migrations, and ACL

- **Dependencies**: Zero new dependencies for `T5-01`..`T5-04` (`crates/execution-manager` uses existing workspace crates). External runtime/DAP adapters (`netcoredbg`, `debugpy`, Node inspector) are out-of-process, optional, and require separate license/supply-chain approval before bundling or pinning.
- **Database**: Existing `0001_foundation.sql` already includes `execution_runs` and `execution_logs`; any schema additions (`batch_runs`, `callable_registry`) require a separately approved `0007_execution_runtime.sql` migration.
- **Commands & ACL**: Active ACL is exactly **47** entries, main-window only (`capabilities/main.json`, [ADR-045](adr/ADR-045.md)). ACL membership does not enable a dispatch path; Stage F2 (`netcoredbg`) and Stage F3 (`external_batch`) handlers fail closed at production gates, and `gms_inspect` / native execution remain inactive.

## 7. Sequenced task breakdown

| ID | Task | Dependencies | Scope & Expected Modules | Approval Gate |
|---|---|---|---|---|
| **T5-01** | Execution & DAP contracts + codegen | None | `contracts/execution.schema.json`, `contracts/debug.schema.json`, `tools/codegen/execution.mjs` | Plan approval |
| **T5-02** | `crates/execution-manager` core & state machine | T5-01 | `crates/execution-manager/src/{lib,state,limits,recovery}.rs` | Plan approval |
| **T5-03** | Mock runtime & mock DAP adapter | T5-02 | `crates/execution-manager/src/{mock_runtime,mock_dap}.rs` | Plan approval |
| **T5-04** | Workflow-to-Runtime dispatch bridge | T5-02, T5-03 | `crates/execution-manager/src/workflow_dispatch.rs` | Plan approval |
| **T5-05** | Host-neutral `.NET` / `Python` / `JS` worker adapters | T5-02 | `crates/execution-manager/src/workers/` | **Runtime/adapter gate** |
| **T5-06** | Batch execution engine | T5-02, T5-03 | `crates/execution-manager/src/batch.rs` | Plan approval |
| **T5-07** | Studio Run, Batch & Debug UI + Monaco markers/stack | T5-01..T5-06 | `apps/studio/src/execution/`, `apps/studio/src/debug/` | Plan approval |
| **T5-08** | Native qualification (`MVX-0035`..`0038`, `0043`, `0045`) | T5-02, Bridge | `native/src/MacroVix.Bridge/`, `crates/workbench/` | **Separate native auth** |
| **T5-09** | Proposed Tauri commands & permission-diff gate | T5-02..T5-07 | `apps/studio/src-tauri/src/execution_commands.rs`, `capabilities/main.json` | **Separate ACL approval** |
| **T5-10** | Real-window desktop acceptance extension | T5-09 | `apps/studio/e2e/execution-acceptance.mjs` | Plan approval |
| **T5-11** | Full regression, interactive `verify.ps1` & fresh clone | T5-10 | `scripts/verify.ps1`, `scripts/clean-checkout-verify.ps1` (interactive desktop) | Interactive run |
| **T5-12** | Phase 5 exit review & closure ADR | T5-11 | `docs/PHASE_05_EXIT_REVIEW.md`, `docs/adr/ADR-041.md` | Exit review |

**Critical path**: `T5-01` → `T5-02` → `T5-03` → `T5-04` / `T5-06` → `T5-07` → `T5-09` → `T5-10` → `T5-11` → `T5-12`.
**Parallelizable offline streams** (after `T5-02`): Stream A (`T5-03` Mock Runtime/DAP), Stream B (`T5-04` Workflow Dispatch), Stream C (`T5-06` Batch Engine).

## 8. Verification strategy & explicit approval gates

- **Automated**: Cross-language TS/Rust/C# fixtures, runtime state-machine & `UNKNOWN` recovery tests, timeout/cancellation tests, authorization/grant-expiry negative tests, mock DAP & batch collision tests, real-window Playwright suites, and preserved Phase 0–4 regressions.
- **Interactive desktop smoke**: `scripts/verify.ps1` and `scripts/clean-checkout-verify.ps1` must be executed in an interactive Windows desktop PowerShell session to qualify `scripts/desktop-smoke.ps1`.
- **Approval Gates**:
  1. **Gate 1 (Current)**: Approve `PHASE_05_PLAN.md` (`T5-01`..`T5-04`, `T5-06`, `T5-07` offline/mock scope).
  2. **Gate 2**: External runtime/DAP adapter & `0007_execution_runtime.sql` migration approval (before `T5-05` if needed).
  3. **Gate 3**: Separate operator native qualification authorization (before `T5-08`).
  4. **Gate 4**: Separate incremental permission-diff approval (before `T5-09`).
