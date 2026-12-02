# Phase 5 — T5-09 Production Permission & Migration Review Package (PROPOSED, INACTIVE)

Status: **PROPOSED — NOT REGISTERED, NOT GRANTED, NOT ACTIVE.** Active production ACL remains **exactly 33** in `apps/studio/src-tauri/capabilities/main.json`.

## 1. Proposed exact command and permission increment (33 → 40)

| Command | Permission | Classification | Capability / Grant | External / Native Reachability |
|---|---|---|---|---|
| `execution_run` | `allow-execution-run` | Execution (mock or gated runtime) | `execute_runtime` (mock) / `execute_native` (native) | Mock offline only until `T5-05`/`T5-08` |
| `execution_cancel` | `allow-execution-cancel` | Cooperative cancellation | Registered workspace + active `executionId` | Signals `AtomicBool`; never claims native rollback |
| `execution_status` | `allow-execution-status` | Read-only status/history | Registered workspace | In-memory / DB metadata only |
| `debug_session_start` | `allow-debug-session-start` | Debug session start | `execute_runtime` | Mock DAP only until `T5-05` |
| `debug_session_step` | `allow-debug-session-step` | Debug step/terminate | Active `sessionId` | Mock DAP only; `vba` returns `unsupported` |
| `batch_run` | `allow-batch-run` | Bounded batch (`<= 256` items) | `execute_runtime` + collision policy | Mock batch only until `T5-08` |
| `gms_inspect` | `allow-gms-inspect` | Read-only GMS metadata | `read_only` | Metadata-only until `MVX-0035`/`MVX-0037` |

## 2. Proposed SQLite migration (`0007_execution_runtime.sql` — NOT created)

Inspection of `migrations/0001_foundation.sql` and `0005_workbench_grant_scope.sql` confirmed `execution_runs`, `execution_logs`, `batch_runs`, and `execute_runtime`/`execute_native` grant scopes do not yet exist in SQLite. A separate migration `0007_execution_runtime.sql` is required before persisting execution/batch runs or issuing DB-backed execution grants (never reusing `workbench_write`).

## 3. Literal capability diff (proposed only — NOT applied)

```diff
--- a/apps/studio/src-tauri/capabilities/main.json
+++ b/apps/studio/src-tauri/capabilities/main.json
@@ -35,6 +35,13 @@
     "allow-form-validate",
     "allow-form-resolve-events",
     "allow-workflow-validate",
-    "allow-workflow-simulate"
+    "allow-workflow-simulate",
+    "allow-execution-run",
+    "allow-execution-cancel",
+    "allow-execution-status",
+    "allow-debug-session-start",
+    "allow-debug-session-step",
+    "allow-batch-run",
+    "allow-gms-inspect"
   ]
 }
```
