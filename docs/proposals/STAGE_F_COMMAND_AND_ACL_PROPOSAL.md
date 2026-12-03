# Stage F Exact Command & ACL Proposal (Inactive)

**Current Production ACL:** **39** entries (`apps/studio/src-tauri/capabilities/main.json`, `main` window only).  
**Proposed Stage F Additions:** **6** new typed commands (`39 -> 45` total if all Stage F capabilities are approved together).

| Proposed Command | Required Scope | Request / Response | Mutation | Recovery | Frontend Consumer | Proposed Permission ID |
|---|---|---|---|---|---|---|
| `build_workspace_preview` | `build_workspace` | `CSharpBuildPreviewRequest` / `CSharpBuildPreview` | Read-only (stages nothing) | None | `ExecutionPanel` (Build tab) | `allow-build-workspace-preview` |
| `build_workspace_run` | `build_workspace` | `CSharpBuildRunInput` / `CSharpBuildResult` | Stages & compiles `.cs` -> `.dll` | `UNKNOWN` on timeout/cancel | `ExecutionPanel` (Build tab) | `allow-build-workspace-run` |
| `build_workspace_cancel` | `build_workspace` | `BuildCancelRequest` / `BuildCancelResult` | Terminates Job Object | `recoveryRequired=true` | `ExecutionPanel` (Build tab) | `allow-build-workspace-cancel` |
| `debug_external_start` | `debug_external` | `ExternalDebugStartRequest` / `ExternalDebugSession` | Spawns contained DAP adapter | `UNKNOWN` on adapter crash | `ExecutionPanel` (Debug tab) | `allow-debug-external-start` |
| `debug_external_command` | `debug_external` | `ExternalDebugCommandRequest` / `ExternalDebugState` | Steps/breakpoints/vars | Invalidates stale refs | `ExecutionPanel` (Debug tab) | `allow-debug-external-command` |
| `batch_external_run` | `execute_runtime` + per-item `runtime_consents` | `ExternalBatchRunInput` / `ExternalBatchResult` | Multi-item contained workers | Halts on `UNKNOWN` | `ExecutionPanel` (Batch tab) | `allow-batch-external-run` |

**Note:** `execute_native` and `gms_inspect` (`40th` native command) remain **separate and inactive** pending `NQ-03b` / `NQ-07` / `NQ-08`.
