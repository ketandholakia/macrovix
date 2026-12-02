# Phase 5 — T5-05 External Runtime & DAP Adapter Approval Package (PROPOSED, INACTIVE)

Status: **PROPOSED — NOT INSTALLED, NOT ACTIVATED.**

## 1. Proposed external runtimes and debug adapters

| Runtime | Executable / Adapter | Proposed Version | Distribution & License | Supply-Chain & Fingerprinting |
|---|---|---|---|---|
| **.NET (C# / VB.NET)** | `dotnet.exe` + `netcoredbg` | `.NET 10.0.404` (pinned `global.json`) + `netcoredbg` (MIT, pinned release) | Microsoft Official / Samsung MIT release | Absolute path pin, Authenticode / SHA-256 verification, no `PATH` lookup |
| **Python** | `python.exe` + `debugpy` | `Python 3.12.x` + `debugpy` (MIT, pinned wheel hash) | python.org / PyPI hash-locked | Absolute path pin, SHA-256 verification, isolated `-I -s` flags |
| **JavaScript** | `node.exe` + built-in `--inspect` | `Node v26.13.1` (pinned `package.json`, MIT) | Official Node.js x64 | Absolute path pin, SHA-256 verification, `--frozen-lockfile` |

## 2. Process containment, isolation, and limitations

- **Process creation & containment**: `CREATE_SUSPENDED` + Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, memory cap, active process limit), restricted inherited handles (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`), sanitized environment (no inherited user/cloud credentials).
- **Filesystem & Network**: Brokered SDK mode accesses workspace files via Rust `ProjectService` only; trusted unrestricted scripts require explicit operator consent and `Trusted` workspace.
- **Timeout, cancellation, and recovery**: Cooperative cancel token + hard `timeoutMs` (`<= 300,000` ms) -> `TerminateJobObject` with PID/start-time termination witness. Interrupted runs enter `UNKNOWN` if external side effects are unconfirmed.
- **Explicit limitation**: A pinned executable and Windows Job Object **do not** constitute a security sandbox for arbitrary user scripts; untrusted code must never be run without explicit operator trust and consent.
