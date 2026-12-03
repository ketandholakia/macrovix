# Phase 5 Completion Matrix & Prebuilt .NET Readiness Assessment

> **Phase 5 Status:** **IN PROGRESS (NOT COMPLETE)**. Mandatory native release gates (`NQ-03b`, `NQ-07`, `NQ-08`), Stage F capabilities (controlled C# workspace builds, external DAP debuggers `debugpy`/`netcoredbg`, external batch execution), final interactive desktop verification, and clean-checkout verification remain open.

## 1. Capability Classification

| Category | Capability | Status | Evidence / Notes |
|---|---|---|---|
| **Implemented & Qualified** | Stage A Mock Execution, Mock DAP & Mock Batch (`33 -> 39` ACL) | Active | `execution-acceptance.mjs` **21/21**, `execution_tests.rs` **7/7** |
| **Implemented & Qualified** | Stage B Synthetic `.NET 10.0.15` & `Node v26.13.1` Workers | Active | `stage-b-external-acceptance.mjs`, `external_worker_tests.rs` **3/3**, `durable_runtime_integration.rs` **1/1** |
| **Implemented & Qualified** | Stage C Controlled Workspace Node.js (`.mjs` + local ES module closure) | Active | `ExecutionPanel.tsx`, `runtime_consent.rs` (`StagedWorkspaceScript`), `stage-c-workspace-acceptance.mjs` |
| **Implemented & Qualified** | Backend-Issued Unpredictable Preview Gate & Single-Use Consent (`0008`) | Active | `AuthoritativeExecutionPreview` (`previewId` via `BCryptGenRandom`, atomic removal), `migration_0008_tests.rs` **3/3** |
| **Implemented & Qualified** | Handle-Locked Immutable Staging & Job Object Containment | Active | `StagedArtifact` / `StagedWorkspaceScript` (`FILE_SHARE_READ` + dir/ancestor no-delete), `runtime_consent_tests.rs` **3/3** |
| **Implemented & Qualified** | Source-First Callable Discovery (`NQ-04`) | Active (Read-Only) | `callable_discovery_tests.rs` **2/2** (`authorizes_native_execution = false`) |
| **Implemented & Qualified** | Stage D Controlled Prebuilt `.NET` Workspace Execution (`.dll` + `.runtimeconfig.json` + `.deps.json` + managed/native closure) | Active | `ExecutionPanel.tsx`, `analyze_prebuilt_dotnet_closure` & `StagedPrebuiltDotnet`, `stage-d-dotnet-acceptance.mjs` **12/12** |
| **Implemented & Qualified** | Stage E Migration `0009` & Controlled Python 3.13.16 Workspace Execution (`.py` + stdlib + local `.py` closure, `-E -s -S -B`, 4 DLL SHA-256 locks) | Active | [0009_python_runtime_support.sql](../migrations/0009_python_runtime_support.sql), `migration_0009_tests` **2/2**, `ExecutionPanel.tsx`, `StagedWorkspacePython`, `stage-e-python-acceptance.mjs` |
| **Test-Only Qualified & Gated (Stage F)** | Controlled Offline C# Workspace Build (`CSHARP_WORKSPACE_BUILD_ENABLED = false`, `generate_restricted_sdk_csproj`), Full Stdio DAP (`EXTERNAL_DEBUGGER_ENABLED = false`, `debugpy 1.8.22` & `netcoredbg 3.2.0-1092` unsigned), External Batch Plan | **Test-Only (Production INACTIVE)** | `csharp_build_feasibility_tests.rs` **3/3**, `external_dap_feasibility_tests.rs` **4/4**; proposals in [STAGE_F_IMPLEMENTATION_PROPOSALS.md](proposals/STAGE_F_IMPLEMENTATION_PROPOSALS.md) |
| **Unsupported (Refused)** | Arbitrary `.NET` MSBuild/NuGet builds, `npm install`, `package.json` scripts, `pip` / third-party site-packages, CJS `require()`, dynamic `import()`, `__import__`, bare npm specifiers, `with`/`assert` import attributes, escaped specifiers, `file:`/`http:` URLs | Refused | Fail-closed in `tokenize_js_for_esm`, `analyze_mjs_dependency_closure`, `analyze_py_dependency_closure`, `analyze_prebuilt_dotnet_closure`, and `build_authoritative_execution_preview` |
| **Unsupported (Refused)** | Production C# workspace builds, Production external debuggers (`debugpy`/`netcoredbg`), Node `--inspect`, External Batch, Native VBA debugging | Inactive / Refused | Isolated tools installed & qualified in test-only suites; production build/debugging/batch disabled |
| **Mandatory Blocked Gates** | `NQ-03b` (`GMSProjects.Load` `RPC_E_SERVERFAULT` `UNKNOWN`), `NQ-07` (Native Execution), `NQ-08` (Native Debugger Handoff) | **BLOCKED** | Preserved per [ADR-041](adr/ADR-041.md) & [ADR-042](adr/ADR-042.md); zero CorelDRAW COM contact |
| **Deferred (Phase 7)** | Companion Add-In & Macro Integration | Deferred | [PHASE_05_COMPANION_FEASIBILITY.md](PHASE_05_COMPANION_FEASIBILITY.md) |

## 2. T5-05 & T5-09 Reconciliation
- **T5-05 (External Runtimes):** `.NET` (synthetic + Stage D prebuilt workspace), `Node.js` (synthetic + Stage C `.mjs` local closure), `Python 3.13.16` (Stage E `.py` stdlib + local closure with `-E -s -S -B` and `0009` consent), Job Object containment + handle locks implemented; **Stage F C# workspace builds, `debugpy`, `netcoredbg`, Node `--inspect`, and external batch remain inactive/outstanding**.
- **T5-09 (Permissions & ACL):** Active ACL remains **39** (`main` window only; `execute_runtime` enforced in DB/Rust). `gms_inspect` (`40th` command) and `execute_native` scope remain **inactive** pending `NQ-03b` / `NQ-07` / `NQ-08`.
- **Release Readiness:** Final interactive desktop verification and clean-checkout verification are still required before any Phase 5 closure.
