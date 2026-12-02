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

- **Python**: `Python 3.13.17` Windows x64 (`https://www.python.org/ftp/python/3.13.17/python-3.13.17-amd64.exe`, SHA-256 `5da012101ba2e17113a9a1cd901e9ce1441086f2b7ecb5de06ec94163899a190`, PSF Authenticode + Sigstore, PSF License). Per-user local install (`%LOCALAPPDATA%\Programs\Python\Python313`, **no admin elevation required**); security maintenance until Oct 2029.
- **`debugpy`**: `debugpy-1.8.22-cp313-cp313-win_amd64.whl` (`https://pypi.org/project/debugpy/1.8.22/#files`, SHA-256 `f49b1d6cecf326b63c06d7f517e4a6642777f758c58cb799e7bc5a6dd74721c2`, MIT License, `--require-hashes` into isolated venv).
- **`netcoredbg`**: `3.1.3-1062` (`https://github.com/Samsung/netcoredbg/releases/tag/3.1.3-1062`, `netcoredbg-win64.zip` SHA-256 `c67ae052e0bcb9ce37000f261e2d397a0d5b6615cafe30c868239a78598dfb37`, MIT License; requires `.NET 10.0.15` CoreCLR compatibility check before enablement).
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
- Keep Python (`Python 3.13.17`), `debugpy`, and `netcoredbg` uninstalled, keep Node `--inspect` disabled, and keep arbitrary user-script execution disabled.
