# Phase 5 — Stage F2-R1: live netcoredbg host qualification on the hardened dispatch path

Status: **F2-R1 LIVE ACCEPTANCE PASS (33/33, 2026-12-29).** The real Studio desktop executable, built with `NETCOREDBG_DEBUGGER_ENABLED` temporarily enabled as an **uncommitted lab change** (reverted and proven restored immediately after), dispatched the real installed `netcoredbg 3.2.0-1092` adapter under Job Object watchdog containment and completed the full ADR-047 recovery loop live. Production dispatch remains **disabled** (`NETCOREDBG_DEBUGGER_ENABLED = false`); enabling it is a separate operator decision.

## 1. Host state and adapter provenance (verified 2026-12-28/29)

- `netcoredbg.exe` at `%LOCALAPPDATA%\MacroVix\tools\netcoredbg-3.2.0-1092\netcoredbg\netcoredbg.exe`: SHA-256 `23FC802866A03C5AA02484937D61ECBCCF0CA731718D1840B0871F153340A823` — **matches** `EXPECTED_NETCOREDBG_SHA256` and the Stage F disclosure record (unsigned upstream binary; explicit `NotSigned` disclosure surfaced in the API output and asserted by the acceptance).
- `debugpy-venv` `python.exe`: SHA-256 `21BBA195C88BCC007C8FD8E99603E9C0D82BE1E08CFF2F23BD5B2264F3148289` — **matches** `EXPECTED_DEBUGPY_VENV_PY_SHA256` (debugpy dispatch stays disabled; the pin is re-verified for completeness).
- Adapter-only live feasibility already existed as a gated Rust test (`external_dap_feasibility_tests`): it builds a tiny `net10.0` debuggee and drives real stdio DAP directly against the pinned binary. R1 adds what that test cannot cover: the **production dispatch path** (grants, trust, workspace containment, durable persistence, watchdog, bounded DAP exchange, reconciliation) exercised through the real window.

## 2. ADR-048: the recovery-resolution gap closed before R1

`resolve_external_debug_recovery_inner` (ADR-047 §7) was implemented and unit-tested but wired to **no Tauri command and no capability grant** — after a Studio crash mid-debug-session, external debugging was permanently blocked with no production path to reconcile. [ADR-048](adr/ADR-048.md) authorizes the F1-parity fix: the `debug_external_resolve_recovery` command (reuses `Scope::DebugExternal`; explicitly **not** gated on the dispatch flag, mirroring `build_workspace_resolve_recovery`), the 48-entry ACL, and the assertion updates (`security_tests`, `release-acceptance.mjs`, Stage E/F1/F3 e2e scripts). Verified: `security_tests` **12/12**, `debug_commands` **4/4**, `cargo fmt`/`clippy -D warnings` PASS (`bdd70da`).

## 3. Acceptance evidence

- Harness: [stage-f2-netcoredbg-acceptance.mjs](../apps/studio/e2e/stage-f2-netcoredbg-acceptance.mjs) (R1 refresh: negatives, live DAP lifecycle, durable-evidence assertions via `node:sqlite`, crash/restart loop; commits `0c58fb5`, `5d0f22e`, `3ba7588`).
- Evidence log (local, git-ignored): `%TEMP%\opencode\macrovix-tools-dl\f2r1-acceptance.log` — SHA-256 `A31B4097551FD230A445C72CCF185C6F499689BC86BEF652BB0C61B632856D9A`, 42 lines, 33 `PASS [n]` checks, harness **exit 0**.
- Full `verify.ps1` gate on the F2-R1 code state (toolchain pins, lockfile supply-chain policy, codegen, typecheck, vitest + protocol suites, C# 0-warning builds, release desktop smoke over the real WebView2 window, and the complete Rust suite including the 48-entry `security_tests` allowlist and IPC 10/10): **exit 0** (2026-12-29). The recording commits for this document are documentation-only.

### Window A — production dispatch happy path (checks 1–19)

Gate/grant negatives (missing `debug_external` grant refused even with `execute_runtime`/`build_workspace`; `debugpy` refused; unconfirmed launch refused), the real adapter launch with verified SHA-256 pin + unsigned disclosure, **witness-before-resume** (`debug_process_witnesses` row active, root PID alive, before dispatch completed), unsupported DAP commands (`evaluate`/`setVariable`/`attach`) refused, the live stdio DAP lifecycle (`initialize` → capabilities, `launch`, `configurationDone`, typed `next` with generation increment), stale-generation refusal, and clean disconnect terminating the session with `recovery_required = 0`, a **finalized witness** (quiescence proven, zero remaining processes) and a `live_job_object` quiescence row. ACL asserted exactly **48**.

### Window B — crash/restart reconciliation loop (checks 20–33)

A debug session was dispatched, its durable witness verified alive, and the Studio OS process was **SIGKILL**ed. The Job Object kill-on-close reaped the contained `netcoredbg` PID (verified via OS liveness), and the surviving watchdog companion recorded `watchdog_job_object` quiescence evidence whose `worker_pid` matched the persisted witness identity. On restart against the identical disposable state: startup reconciliation marked the interrupted session `unknown` / `recovery_required = 1`; new session launches were refused with the unresolved-recovery block; unconfirmed resolution was refused; operator-confirmed resolution was accepted with verified Job Object quiescence evidence (`debug_recovery_resolutions` append-only single-shot row); replay was refused; the historical `unknown` lifecycle was preserved; and a fresh debug session dispatched and disconnected cleanly afterwards.

### Lab gate mechanics (fail-safe)

The only working-tree change during the live run was `NETCOREDBG_DEBUGGER_ENABLED: bool = false → true` in `crates/execution-manager/src/external_debugger.rs` (uncommitted). Immediately after the run the constant was reverted and the restoration proven: rebuilt Studio, `security_tests` **12/12**, `external_dap_feasibility_tests` **5/5** (which asserts the production-disabled state), clean tree. No orphaned `macrovix-studio`/`netcoredbg` processes remained. The release/package provenance (F1-R7 §1) is unaffected: the qualified pair was cut from code `36d0131` and is pinned by artifact hashes, so later source changes — including this lab flip and the committed ADR-048 ACL change — do not alter those artifacts; a future package re-cut would be built from code that includes ADR-048.

## 4. Differences from the prior Stage F2 acceptance (44-entry-ACL era)

| Dimension | Prior script | R1 refresh |
| --- | --- | --- |
| ACL check | 47 entries (comment said 44) | 48 entries (ADR-048) |
| Watchdog containment | Not asserted (pre-hardening dispatch) | Witness-before-resume + finalized witness + quiescence evidence asserted in SQLite |
| Crash/restart | Not covered | Full ADR-047 §7 loop with the ADR-048 resolution command |
| Recovery block | Not covered | Startup-reconciliation refusal + unconfirmed refusal + replay refusal |
| DAP lifecycle | Same (initialize/launch/configurationDone/next/stale/disconnect) | Same, against the hardened bounded exchange |

## 5. Remaining for F2 sign-off

- Operator formal decision on Stage F2 production activation (enable `NETCOREDBG_DEBUGGER_ENABLED` with the F1-parity disclosure flow; ADR-044 remains proposed/unapproved for the overall scope).
- A debug recovery surface in the Studio UI is deferred to that activation step (ADR-048 §4).
- `EXTERNAL_DEBUGGER_ENABLED` (service-level constant) remains `false`; it is asserted only by the feasibility tests and does not gate the Studio dispatch path.
- Stage F3 (`EXTERNAL_BATCH_ENABLED = false`) host qualification remains open; `NQ-03b`/`NQ-07`/`NQ-08` native gates remain blocked per ADR-041/ADR-042.
