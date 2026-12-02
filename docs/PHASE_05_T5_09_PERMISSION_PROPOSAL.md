# Phase 5 — T5-09 Production Permission, Authorization & Migration Review Package (PROPOSED, INACTIVE)

Status: **STAGE A ACTIVE (`33 -> 39` ACL, `0007_execution_runtime.sql` mock-only applied); STAGE B (`gms_inspect`, `execute_runtime`, `execute_native`) PROPOSED — NOT ACTIVE.**
Active production ACL is **39** in [main.json](file:///d:/ketan/github/macrovix/apps/studio/src-tauri/capabilities/main.json) (`main` window only).

## 1. Literal Capability Diff (Proposed Only — NOT Applied)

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

### Staged Permission Activation Option
- **Stage A (Offline/Mock-Safe Subset — 6 commands)**: `execution_run` (restricted to `runtime = "mock"`), `execution_cancel`, `execution_status`, `debug_session_start` (`runtime = "mock"` or `"vba"` -> `unsupported`), `debug_session_step` (`mock` only, including `setBreakpoints` / `stepOver` / `stepInto` / `stepOut` / `continue` / `pause` / `terminate`), and `batch_run` (`runtime = "mock"`). Zero native COM or external process reachability.
- **Stage B (Gated External / Native Unlock)**: `gms_inspect` (after `NQ-03`/`NQ-05`), external runtime dispatch in `execution_run`/`debug_session_*` (after `T5-05`), and native CorelDRAW dispatch in `execution_run`/`batch_run` (after `NQ-07`/`NQ-08`).

## 2. Detailed Command & Security Specification (7 Proposed Commands)

1. **`execution_run` (`allow-execution-run`)**
   - *Request / Response*: `ExecutionRequest` (`schemaVersion: 1`, `executionId`, `projectId`, `sessionId`, `runtime`, `entryPoint`, `timeoutMs` `1..=300000`, `permissionProfileId`, `argumentsSummary`) → `ExecutionResult`.
   - *Allowed variants*: `mock` (Stage A); `dotnet`/`python`/`javascript` (post-`T5-05`); `native` (post-`T5-08`).
   - *Scope & Capability*: Registered `workspace_id`, verified `actor`; `mock.run` / `execute_mock`, `execute_runtime`, or `execute_native`.
   - *Live authorization & Expiry/Revocation*: Re-checked at dispatch; expired/revoked grant returns `FAILED` + `NOT_DISPATCHED`.
   - *Limits & Persistence*: Max 2 concurrent, 16 pending, 64 KiB args, 2,000 log lines / 512 KiB; persisted to `execution_runs` + `execution_logs`.
   - *Reachability*: Mock = none; External = Job Object worker (post-`T5-05`); Native = CorelDRAW bridge (post-`T5-08`).
   - *Cancellation & Negative Tests*: Pre-dispatch -> `Cancelled`/`NOT_DISPATCHED`; post-dispatch -> `Unknown`/`UNKNOWN`; tests reject duplicate `executionId`, expired/revoked grant, unknown project, >64 KiB params.

2. **`execution_cancel` (`allow-execution-cancel`)**
   - *Request / Response*: `ExecutionCancelRequest` (`executionId`, `sessionId`) → `ExecutionCancelResult` (`executionId`, `accepted`, `lifecycle`, `rpcOutcome`).
   - *Allowed variants*: Cooperative cancel signal on active run owned by `(workspace_id, session_id)`.
   - *Scope & Capability*: Registered workspace + active `executionId` owner; no mutation authority granted.
   - *Live authorization & Expiry/Revocation*: Allowed even if execution grant expired mid-run (fail-safe stop).
   - *Limits & Persistence*: Updates `execution_runs` (`cancelled` if pre-dispatch, `unknown` + `recovery_required=1` if post-dispatch).
   - *Reachability*: Signals `AtomicBool` / Job Object termination; never claims native rollback.
   - *Negative Tests*: Unknown `executionId`, cross-workspace cancel, stale `sessionId` refused.

3. **`execution_status` (`allow-execution-status`)**
   - *Request / Response*: `{ projectId, executionId? }` → `ExecutionStatusSnapshot` (bounded run + redacted log slice, `<= 128` history runs).
   - *Allowed variants*: Read-only status/history query.
   - *Scope & Capability*: Registered `workspace_id` + matching `actor`; read-only.
   - *Reachability*: In-memory / SQLite `execution_runs` + `execution_logs` only; zero native/external/FS reachability.
   - *Negative Tests*: Cross-workspace history access refused; secrets remain redacted.

4. **`debug_session_start` (`allow-debug-session-start`)**
   - *Request / Response*: `DebugSessionStartRequest` (`sessionId`, `projectId`, `runtime`, `entryPoint`, `breakpoints[]`) → `DebugSessionStatus`.
   - *Allowed variants*: `mock` (paused at entry), `vba` (`state = "unsupported"` + VBE handoff message), external DAP (post-`T5-05` only).
   - *Limits & Persistence*: Max 4 sessions, 128 breakpoints; ephemeral session state (no arbitrary expression eval).
   - *Negative Tests*: Rejects >4 sessions, >128 breakpoints, external runtime before `T5-05`, unknown project.

5. **`debug_session_step` (`allow-debug-session-step`)**
   - *Request / Response*: `DebugStepRequest` (`sessionId`, `action`, `frameId`, optional `breakpoints[]` for `setBreakpoints`) → `DebugSessionStatus`.
   - *Allowed variants*: Strictly allowlisted DAP lifecycle actions: `stepOver`, `stepInto`, `stepOut`, `continue`, `pause`, `terminate`, `setBreakpoints`. Reconciles full `DEBUGGER_SPEC.md` lifecycle without arbitrary eval.
   - *Limits*: Max 128 stack frames, 256 variables / 64 KiB; stale `sessionId` or `frameId` refused.
   - *Negative Tests*: Post-termination step, `pause` when already paused, `stepOver` while running, stale `frameId` refused.

6. **`batch_run` (`allow-batch-run`)**
   - *Request / Response*: `BatchRunRequest` (`batchId`, `projectId`, `runtime`, `collisionPolicy`, `items[]`) → `BatchRunResult`.
   - *Allowed variants*: `mock` (Stage A); `native` (post-`NQ-08`). Collision policies: `fail`, `skip`, `overwriteWithApproval`.
   - *Limits & Persistence*: Max 256 items, unique `itemId`, max 1 MiB output metadata, explicit operator confirmation for `overwriteWithApproval`; halts on `UNKNOWN` without auto-retry; persisted to `batch_runs`.
   - *Negative Tests*: >256 items, duplicate `itemId`, `overwriteWithApproval` without confirmation, `native` before `NQ-08` refused.

7. **`gms_inspect` (`allow-gms-inspect`)**
   - *Request / Response*: `{ projectId, gmsPath }` → read-only GMS metadata descriptor (components, digests, protection flag).
   - *Allowed variants*: Read-only metadata inspection only; never unlocks protected VBA or modifies GMS files.
   - *Scope & Reachability*: `Trusted` workspace + `ConnectReadOnly` grant; path-contained read; inactive until `NQ-03`/`NQ-05`.
   - *Negative Tests*: Protected GMS bypass attempt, path traversal, `GlobalMacros.gms` mutation refused.

## 3. Execution-Specific Authorization Proposal

Existing `Scope` (`connect_read_only`, `workbench_write`) MUST NOT be overloaded for execution (`workbench_write` is strictly for Studio project/document/layout writes). Three distinct execution scopes are proposed:

- **`execute_mock`**: Offline/simulated runs, mock DAP, and mock batch in any known workspace (zero native/external reachability).
- **`execute_runtime`**: External `.NET` / `Python` / `Node.js` workers (post-`T5-05`); requires `Trusted` workspace, pinned runtime capability, and explicit operator confirmation.
- **`execute_native`**: Native CorelDRAW macro/batch execution (post-`T5-08`); requires `Trusted` workspace, live `ArtworkTarget`, source/digest verification, and explicit per-run operator confirmation.

Each grant binds `(actor, workspace_id, scope)`, enforces positive `expires_at` and nullable `revoked_at` in SQLite, is re-evaluated at Rust dispatch time (never cached across requests), and cannot outlive workspace trust revocation.

## 4. Proposed SQLite Migration (`migrations/0007_execution_runtime.sql` — NOT Created or Applied)

Inspection of `migrations/0001_foundation.sql` through `0006_workbench_revision_token.sql` confirmed that `execution_runs`, `execution_logs`, and `batch_runs` do not exist, and `authorization_grants.scope` is constrained to `('connect_read_only', 'workbench_write')`. Therefore `0007_execution_runtime.sql` is genuinely required before durable execution persistence or DB-backed execution grants can be enabled:

```sql
-- Proposed migrations/0007_execution_runtime.sql (NOT CREATED, NOT APPLIED)
CREATE TABLE authorization_grants_exec (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    scope TEXT NOT NULL CHECK (scope IN (
        'connect_read_only',
        'workbench_write',
        'execute_mock',
        'execute_runtime',
        'execute_native'
    )),
    expires_at INTEGER NOT NULL CHECK (expires_at > 0),
    revoked_at INTEGER CHECK (revoked_at IS NULL OR revoked_at > 0)
) STRICT;

INSERT INTO authorization_grants_exec(id, actor, workspace_id, scope, expires_at, revoked_at)
    SELECT id, actor, workspace_id, scope, expires_at, revoked_at FROM authorization_grants;
DROP TABLE authorization_grants;
ALTER TABLE authorization_grants_exec RENAME TO authorization_grants;
CREATE INDEX authorization_grants_lookup
    ON authorization_grants(actor, workspace_id, scope);

CREATE TABLE execution_runs (
    execution_id TEXT PRIMARY KEY CHECK (length(execution_id) > 0),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    project_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    grant_scope TEXT NOT NULL CHECK (grant_scope IN ('execute_mock', 'execute_runtime', 'execute_native')),
    runtime TEXT NOT NULL CHECK (runtime IN ('mock', 'dotnet', 'python', 'javascript', 'native')),
    lifecycle TEXT NOT NULL CHECK (lifecycle IN ('queued', 'validating', 'awaitingApproval', 'running', 'completed', 'failed', 'cancelled', 'unknown')),
    rpc_outcome TEXT NOT NULL CHECK (rpc_outcome IN ('NOT_DISPATCHED', 'SUCCEEDED', 'FAILED', 'UNKNOWN')),
    recovery_required INTEGER NOT NULL DEFAULT 0 CHECK (recovery_required IN (0, 1)),
    error_code TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL CHECK (created_at > 0),
    updated_at INTEGER NOT NULL CHECK (updated_at > 0)
) STRICT;

CREATE INDEX execution_runs_workspace_idx
    ON execution_runs(workspace_id, created_at DESC);

CREATE TABLE execution_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    execution_id TEXT NOT NULL REFERENCES execution_runs(execution_id) ON DELETE CASCADE,
    sequence INTEGER NOT NULL CHECK (sequence > 0),
    text TEXT NOT NULL,
    UNIQUE(execution_id, sequence)
) STRICT;

CREATE TABLE batch_runs (
    batch_id TEXT PRIMARY KEY CHECK (length(batch_id) > 0),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    runtime TEXT NOT NULL CHECK (runtime IN ('mock', 'native')),
    collision_policy TEXT NOT NULL CHECK (collision_policy IN ('fail', 'skip', 'overwriteWithApproval')),
    item_count INTEGER NOT NULL CHECK (item_count >= 0 AND item_count <= 256),
    completed_count INTEGER NOT NULL DEFAULT 0,
    failed_count INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL CHECK (created_at > 0)
) STRICT;
```
