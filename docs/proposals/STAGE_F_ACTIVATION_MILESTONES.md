# Stage F1, F2, and F3 Production Activation Proposals (Inactive)

All three milestones are independently approvable and currently **DISABLED** (`main.json` ACL = 39, no migration `0010` registered).

## Stage F1: Controlled C# Workspace Compilation
- **Migration:** `0010_stage_f_authorization.sql` (`build_workspace` scope + `build_runs` table)
- **Capability Flag:** `CSHARP_WORKSPACE_BUILD_ENABLED = true`
- **Commands & ACL (+3):** `build_workspace_preview`, `build_workspace_run`, `build_workspace_cancel`
- **Studio Integration:** Enable `ExecutionPanel.tsx` Build tab (`Build` / `Cancel Build`), compiler diagnostics navigation, separate post-build `execute_runtime` approval.
- **Rollback & Recovery:** Timeout/cancel terminates Job Object and records `UNKNOWN` (`recovery_required = 1`); build never auto-executes output `.dll`.

## Stage F2: Qualified External Debugging
- **Capability Decisions:**
  - **`netcoredbg 3.2.0-1092`:** Recommended for Stage F2 production activation (stdio DAP only, pinned SHA-256 `23FC802866A03C5AA02484937D61ECBCCF0CA731718D1840B0871F153340A823`, explicit `NotSigned` disclosure accepted by operator).
  - **`debugpy 1.8.22`:** **Keep DISABLED** in production (`DEBUGPY_ENABLED = false`) because its internal `127.0.0.1` adapter-to-debuggee TCP socket lacks per-session cryptographic peer authentication.
- **Migration:** `0010_stage_f_authorization.sql` (`debug_external` scope + `external_debug_sessions` table)
- **Commands & ACL (+2):** `debug_external_start`, `debug_external_command`
- **Rollback & Recovery:** Adapter crash/timeout kills Job Object and invalidates all session `frameId`/`variablesReference` handles.

## Stage F3: Controlled Mixed-Runtime External Batch Execution
- **Migration:** Reuses `0008`/`0009` `runtime_consents` + `batch_runs`/`batch_items` (no new scope required beyond `execute_runtime` + per-item single-use consent).
- **Capability Flag:** `EXTERNAL_BATCH_ENABLED = true` (`MAX_EXTERNAL_BATCH_CONCURRENCY = 2`)
- **Commands & ACL (+1):** `batch_external_run`
- **Rollback & Recovery:** Any item entering `UNKNOWN` halts dispatch of all remaining items and blocks subsequent batches until operator reconciliation.
