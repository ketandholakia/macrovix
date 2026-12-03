# Phase 5 — T5-05 External Runtime & DAP Adapter Approval Package (PROPOSED, INACTIVE)

Status: **PROPOSED — NOT INSTALLED, NOT ACTIVATED.**

## 1. Runtime & Debugger Adapter Reconciliation

Per [PHASE_05_PLAN.md](PHASE_05_PLAN.md), Phase 5 authorizes external workers only for **.NET**, **Python**, and **JavaScript (Node.js)**. **PowerShell execution is NOT proposed or authorized** as a Phase 5 runtime capability.

Application runtimes and debugger adapters are kept strictly distinct:

| Tier | Runtime | Executable / Adapter | Exact Pinned Version | Official Distribution Source | License & Redistribution | Fingerprint & Supply-Chain Verification | Required Dependencies |
|---|---|---|---|---|---|---|---|
| **Runtime** | **.NET (C# / VB.NET)** | `dotnet.exe` | `.NET 10.0.404` (`global.json` pinned) | Microsoft Official (`dotnet.microsoft.com`) | MIT / .NET Runtime; user-installed SDK (not bundled in repo) | Absolute path pin, Authenticode signature + SHA-256 verification; zero `PATH` lookup | None in `Cargo.toml` / `package.json` |
| **Adapter** | **.NET DAP** | `netcoredbg` | Pinned release tag (e.g. `3.1.2-1054`) | Samsung `github.com/Samsung/netcoredbg` | MIT; optional sidecar download with SHA-256 manifest | Absolute path pin + SHA-256 digest check against pinned manifest | None until `T5-05` |
| **Runtime** | **Python** | `python.exe` | `Python 3.12.x` x64 (exact build pinned at activation) | `python.org` Official Windows x64 | PSF License; user-installed, not redistributed | Absolute path pin, Authenticode + SHA-256 verification; `-I -s -E` isolated flags | None in workspace |
| **Adapter** | **Python DAP** | `debugpy` | Hash-pinned wheel (`debugpy==1.8.x`) | PyPI (`pypi.org/project/debugpy`) | MIT; installed only in isolated venv via `--require-hashes` | Wheel SHA-256 hash lock + venv integrity check | Isolated venv only |
| **Runtime** | **JavaScript** | `node.exe` | `Node v26.13.1` x64 (pinned `package.json` `engines`) | `nodejs.org` Official Windows x64 | MIT; user-installed, not redistributed | Absolute path pin, Authenticode + SHA-256 verification; `--frozen-lockfile` | None new |
| **Adapter** | **JS DAP** | Built-in `--inspect` + DAP bridge | Bundled with `Node v26.13.1` | Official Node.js binary | MIT | Inherits pinned `node.exe` signature + loopback-only `--inspect=127.0.0.1:0` | None new |

## 2. Worker Protocol & Process Containment

- **Proposed Worker Protocol**: Versioned JSON-RPC 2.0 over anonymous stdin/stdout pipes (or authenticated named pipe for DAP), carrying `schemaVersion: 1`, `executionId`, `sessionId`, `generation`, and bounded frames matching [runtime.schema.json](../contracts/runtime.schema.json).
- **Process Creation & Termination Strategy**: Launched via `CreateProcessW` with `CREATE_SUSPENDED`, assigned to a newly created Windows Job Object before `ResumeThread`, and terminated via `TerminateJobObject` on timeout, cancellation, or owner exit.
- **Windows Job Object Containment**: `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, `JOB_OBJECT_LIMIT_ACTIVE_PROCESS` (bounded child count), per-job memory commit limit, and `JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION`.
- **Restricted Handle Inheritance**: `STARTUPINFOEXW` with `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` permitting **only** the worker's stdin, stdout, and stderr pipe handles; all database, IPC, and Tauri handles remain non-inheritable.
- **Filesystem Access Boundaries**:
  - *Brokered SDK mode*: worker has no direct workspace write authority; document/project reads/writes go through Rust `ProjectService` over the worker protocol.
  - *Direct script mode*: requires `Trusted` workspace, live `execute_runtime` grant, and explicit operator confirmation; working directory pinned to workspace root.
- **Network Access Boundaries**: No outbound network capability is granted by MacroVix; DAP `--inspect` / `debugpy` bind strictly to `127.0.0.1` ephemeral ports.
- **Environment & Credential Isolation**: Built from an explicit allowlisted environment block (`SystemRoot`, `TEMP`, `TMP`, runtime-specific isolated home); parent user environment, cloud credentials, Git tokens, and `PATH` are stripped.
- **Execution Authorization**: Requires `Trusted` workspace + live `execute_runtime` grant (distinct from `execute_mock`, `execute_native`, and `workbench_write`) + explicit operator confirmation.
- **Timeout & Cancellation Behavior**: Cooperative cancel token checked first; hard `timeoutMs` (`1..=300,000` ms) triggers `TerminateJobObject`.
- **Descendant Termination Evidence**: Records root PID, process creation timestamp (`FILETIME`), Job Object active-process count (`0` after termination), and exit code witness before releasing the slot.
- **Recovery After Owner Termination**: Any worker active when MacroVix exits or crashes is reconciled on startup as `lifecycle = "unknown"`, `rpcOutcome = "UNKNOWN"`, `recoveryRequired = true`, blocking subsequent runs without automatic replay until operator reconciliation.

## 3. Process Containment vs. Security Sandboxing (Explicit Limitation)

> [!IMPORTANT]
> **A pinned executable and a Windows Job Object provide process lifecycle containment, NOT security sandboxing.**
> Arbitrary Python, Node.js, or .NET user scripts running under the user's Windows token retain OS-level filesystem and network capabilities available to that user account (including reading/writing accessible user files or opening sockets). Untrusted workspaces MUST NEVER execute external runtime workers; external execution is restricted to `Trusted` workspaces with explicit operator consent and a live `execute_runtime` grant.

## 4. Verified Synthetic Worker Feasibility & Artifact Fingerprints

- **.NET (`C:\Program Files\dotnet\dotnet.exe`)**:
  - Executable SHA-256: `0A1B7CA731245DE1F267A9C3C4D1EF8705E0821923FCDD6E0D61C31132F51240` (Authenticode `Valid`, SDK `10.0.404`, Runtime `10.0.15`).
  - Synthetic worker: `native/src/MacroVix.SyntheticWorker/bin/Debug/net10.0/MacroVix.SyntheticWorker.dll` (`5AFEE2B69A204504B1E4CEE3ABDBE5572726CC063F0AC74FD7DC1A5E32BC68D1`); reports `RuntimeInformation.FrameworkDescription`, `System.Private.CoreLib` SHA-256, and entry assembly SHA-256 on `identify`.
- **Node.js (`C:\Program Files\nodejs\node.exe`, `v26.13.1`)**:
  - Executable SHA-256: `F5109DC868EC38703AD8F305E0ACEECE717CB60D4889873F434017AF4E96CCCB` (Authenticode `Valid`).
  - Synthetic worker: `tools/workers/synthetic-node-worker.mjs` (`03CADCEE7218CFEA39BD3A9FA19C056E24D861E17BBB56266DEBB773456284B0`).

## 5. Proposed External Script Trust Policy (NOT Active)

- `WorkspaceTrust::Trusted` alone is **not** sufficient consent for arbitrary script execution.
- Any future `execute_runtime` grant must bind operator approval to: `(workspace_id, actor, runtime, artifact_or_source_sha256, arguments_summary, context_id)`.
- Source/artifact SHA-256 MUST be re-verified immediately before dispatch; any modification between approval and dispatch invalidates consent and fails closed (`NOT_DISPATCHED`).

## 6. Python & External Debugger Dependency Proposals (NOT Installed)

- **Python**: `Python 3.13.3` Windows x64 (`https://www.python.org/ftp/python/3.13.3/python-3.13.3-amd64.exe`, SHA-256 `698f2df46e1a3dd92f393458eea77bd94ef5ff21f0d5bf5cf676f3d28a9b4b6c`, PSF Authenticode + Sigstore `.sigstore` bundle, PSF License). Per-user local install (`-I -s -E` isolated launch, **no admin elevation required**).
- **`debugpy`**: `debugpy-1.8.22-cp313-cp313-win_amd64.whl` (`https://files.pythonhosted.org/packages/d0/f5/c2b3e8260388d7b76bc4e5a3a29648a0ca47dca6a2721d6549ff2d944eee/debugpy-1.8.22-cp313-cp313-win_amd64.whl`, verified via `pypi.org/pypi/debugpy/1.8.22/json`, SHA-256 `f49b1d6cecf326b63c06d7f517e4a6642777f758c58cb799e7bc5a6dd74721c2`, MIT License, `--require-hashes` into isolated venv).
- **`netcoredbg`**: `3.1.3-1062` (`https://github.com/Samsung/netcoredbg/releases/download/3.1.3-1062/netcoredbg-win64.zip`, verified via `api.github.com/repos/Samsung/netcoredbg/releases/tags/3.1.3-1062`, SHA-256 `c67ae052e0bcb9ce37000f261e2d397a0d5b6615cafe30c868239a78598dfb37`, MIT License; requires `.NET 10.0.15` CoreCLR compatibility check before enablement).
- **Node `--inspect` Evaluation**: Remains **disabled**; a random WebSocket path/loopback listener alone is NOT a complete authentication or isolation boundary against same-user local processes.

## 7. Remaining T5-05 Implementation Plan (Post-Synthetic-Worker Qualification)

With `.NET 10.0.15` (`MacroVix.SyntheticWorker.dll`) and `Node v26.13.1` (`synthetic-node-worker.mjs`) protocol, `STARTUPINFOEXW` Job Object containment, descendant termination, and `VerifiedProcessTermination` / `RecoveryWitnessToken` recovery qualified, remaining `T5-05` work stays gated behind operator approval:

1. **Python runtime (`Python 3.13.17` x64, not installed)**: Add pinned per-user executable path + Authenticode/SHA-256 verification and isolated `-I -s -E` launch profile under `STARTUPINFOEXW` Job Object containment.
2. **External debugger adapters (not installed)**: Integrate `debugpy==1.8.22` (`--require-hashes` isolated venv, loopback `127.0.0.1:0`) and evaluate `netcoredbg 3.1.3-1062` against `.NET 10.0.15` CoreCLR; keep Node `--inspect` disabled.
3. **Execution-specific authorization**: Activate `execute_runtime` capability/grant separately from `execute_mock` and `execute_native`, enforcing `Trusted` workspace + live grant re-verification at dispatch.
4. **Artifact-bound execution consent**: Bind operator approval to `(workspace_id, actor, runtime, artifact_or_source_sha256, arguments_summary, context_id)` and fail closed (`NOT_DISPATCHED`) if the file digest changes before dispatch.
5. **Durable external execution recovery**: Persist dispatch intent in `execution_runs` (`0007_execution_runtime.sql`) and require `VerifiedProcessTermination` -> `RecoveryWitnessToken` reconciliation before clearing `UNKNOWN` blocks.
6. **Trusted-script limitations**: Explicitly surface in consent UI that Windows Job Objects provide lifecycle containment, **not** OS security sandboxing against same-user filesystem or network access.

## 8. Next Independently Approvable External Runtime Milestone

Preserving the accepted `.NET 10.0.15` and `Node v26.13.1` synthetic worker qualification, the next independently approvable milestone is **offline `execute_runtime` authorization and artifact-bound consent wiring for `.NET` and `Node.js` synthetic workers only**:
- Wire `execute_runtime` grant + `Trusted` workspace + `(workspace_id, actor, runtime, artifact_or_source_sha256, arguments_summary, context_id)` digest re-verification into `ExecutionManager` / `crates/database` (`execution_runs`) without adding new migrations.
- **Remaining production consent requirements (not yet activated):**
  - Trusted backend consent issuance (UI cannot mint or forge consent records).
  - Exact runtime and artifact identity binding.
  - Atomic single-use consent consumption and persistent replay protection across Studio restarts (persisted in SQLite, not in-memory only).
  - Revocation and expiry checks re-evaluated at dispatch time.
  - Protection against artifact replacement between fingerprint verification and execution (eliminating TOCTOU races via immutable/locked staging or handle-verified execution).
  - Durable recovery integration (`execution_runs` + `VerifiedProcessTermination` / `RecoveryWitnessToken`).
- Keep Python (`Python 3.13.3` / `3.13.0`), `debugpy`, and `netcoredbg` uninstalled, keep Node `--inspect` disabled, and keep arbitrary user-script execution disabled.

## 9. Implemented Migration `0008_external_runtime_consent.sql` & Production Integration Proposal

`migrations/0008_external_runtime_consent.sql` is implemented and qualified (`macrovix-database` `migration_0008_tests.rs` **2/2 PASS**, `execution_persistence_tests.rs` **3/3 PASS**, `apps/studio/src-tauri/tests/durable_runtime_integration.rs` **1/1 PASS**), while `execute_runtime` remains **unissuable** in production (`Scope` in `crates/security` has no `ExecuteRuntime` variant).

### Subsequent Production Integration Proposal for `.NET` and `Node.js` (INACTIVE)
- **Authorization (`execution_run`):** Reuse existing typed `execution_run` / `execution_cancel` / `execution_status` commands (zero new `main`-window ACL entries required beyond `39`), adding `Scope::ExecuteRuntime` to `crates/security` only when authorized.
- **Backend consent issuance:** Only Rust (`ExecutionService`) mints `runtime_consents` rows (`issue_runtime_consent`) after `WorkspaceTrust::Trusted` + project ownership + `StagedArtifact` verification; frontend never supplies digests or consent IDs.
- **Operator confirmation UX & disclosure:** Modal displays exact runtime (`dotnet` / `nodejs`), pinned executable path + SHA-256, staged artifact path + SHA-256, `dependency_manifest_sha256` (`.runtimeconfig.json` / `.deps.json` or `package.json`), canonical arguments, `context_id`, and Windows Job Object containment (non-sandbox) warning.
- **Revocation, recovery & history:** `revoke_runtime_consent` immediately invalidates unconsumed consents; `consume_consent_and_persist_dispatch_intent` re-checks grant + expiry + revocation + `unresolved_recovery_runs` atomically; `UNKNOWN` runs block dispatch until `VerifiedProcessTermination` -> `RecoveryWitnessToken` resolution; `execution_runs` retains full history and `runtime_consents_no_delete_consumed` prevents replay.
- **Capability status & security tests:** UI surfaces `runtimeCapabilityStatus` (`mock` enabled, `dotnet`/`nodejs` gated until Stage B, `python`/debuggers disabled, `native` blocked); requires Stage B real-window Playwright + Rust integration tests covering tamper, expiry, revocation, concurrent consumption, restart replay, and abrupt termination recovery.

Qualified against a disposable test-only SQLite DB in `crates/database/tests/proposed_0008_consent_tests.rs` (**1/1 PASS**). Preserves all existing `authorization_grants` and `execution_runs` rows while adding durable single-use `runtime_consents` with composite `(project_id, workspace_id)` FK and `runtime_consents_single_use_immutable` trigger:

```sql
CREATE TABLE authorization_grants_0008 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    scope TEXT NOT NULL CHECK (scope IN ('connect_read_only', 'workbench_write', 'execute_mock', 'execute_runtime')),
    expires_at INTEGER NOT NULL CHECK (expires_at > 0),
    revoked_at INTEGER CHECK (revoked_at IS NULL OR revoked_at > 0)
) STRICT;

INSERT INTO authorization_grants_0008(id, actor, workspace_id, scope, expires_at, revoked_at)
    SELECT id, actor, workspace_id, scope, expires_at, revoked_at FROM authorization_grants;
DROP TABLE authorization_grants;
ALTER TABLE authorization_grants_0008 RENAME TO authorization_grants;
CREATE INDEX authorization_grants_lookup ON authorization_grants(actor, workspace_id, scope);

CREATE TABLE runtime_consents (
    consent_id TEXT PRIMARY KEY NOT NULL CHECK (length(consent_id) BETWEEN 1 AND 128),
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
    project_id TEXT NOT NULL CHECK (length(project_id) BETWEEN 1 AND 64),
    grant_id INTEGER NOT NULL REFERENCES authorization_grants(id) ON DELETE RESTRICT,
    runtime TEXT NOT NULL CHECK (runtime IN ('dotnet', 'nodejs')),
    executable_sha256 TEXT NOT NULL CHECK (length(executable_sha256) = 64),
    artifact_path TEXT NOT NULL CHECK (length(artifact_path) > 0),
    approved_artifact_sha256 TEXT NOT NULL CHECK (length(approved_artifact_sha256) = 64),
    arguments_summary TEXT NOT NULL,
    context_id TEXT NOT NULL CHECK (length(context_id) > 0),
    issued_at INTEGER NOT NULL CHECK (issued_at > 0),
    expires_at INTEGER NOT NULL CHECK (expires_at > issued_at),
    revoked_at INTEGER CHECK (revoked_at IS NULL OR revoked_at > 0),
    consumed_at INTEGER CHECK (consumed_at IS NULL OR consumed_at > 0),
    consumed_execution_id TEXT CHECK (consumed_execution_id IS NULL OR length(consumed_execution_id) BETWEEN 1 AND 128),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects(id, workspace_id) ON DELETE RESTRICT
) STRICT;

CREATE INDEX runtime_consents_lookup_idx ON runtime_consents(workspace_id, project_id, actor, runtime);

CREATE TRIGGER runtime_consents_single_use_immutable
BEFORE UPDATE ON runtime_consents
WHEN OLD.consumed_at IS NOT NULL OR OLD.revoked_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'runtime consent is single-use and immutable after consumption or revocation');
END;
```
