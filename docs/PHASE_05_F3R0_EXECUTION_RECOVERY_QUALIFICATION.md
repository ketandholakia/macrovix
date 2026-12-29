# Phase 5 — Stage F3-R0: execution recovery resolution live qualification

Status: **F3-R0 LIVE ACCEPTANCE PASS (26/26, 2026-12-29).** The real Studio desktop executable resolved recovery for interrupted external workspace executions on both ADR-049 evidence kinds, with **no dispatch feature gate flipped** — the `nodejs` workspace runtime is production-live (`PYTHON_WORKSPACE_EXECUTION_ENABLED = true` covers the workspace runtime family) and `EXTERNAL_BATCH_ENABLED`, `NETCOREDBG_DEBUGGER_ENABLED`, `DEBUGPY_DEBUGGER_ENABLED`, `EXTERNAL_DEBUGGER_ENABLED` all remained `false` throughout.

## 1. Scope and gap

Interrupted external executions (Studio crash mid-dispatch, in-session timeout, live cancellation) persist `unknown` / `recovery_required = 1` and blocked all subsequent workspace execution dispatch with no production resolution path — the same gap [ADR-048](adr/ADR-048.md) closed for debugging. [ADR-049](adr/ADR-049.md) closes it for executions: migration `0016` (`execution_process_witnesses`), a pre-resume witness hook at all four dispatch sites (stage-B external worker, workspace Node.js, workspace Python, prebuilt .NET), and the `execution_resolve_recovery` command (ACL 48 → 49).

Key structural difference from the debug resolver: execution workers have **no watchdog companion** — containment is the kill-on-close Job Object itself. The crash-window evidence bar is therefore OS-verified process exit of the persisted `(root_pid, creation_time_100ns)` identity plus operator confirmation (documented deviation, ADR-049 §5).

## 2. Acceptance evidence

- Harness: [stage-f3-execution-recovery-acceptance.mjs](../apps/studio/e2e/stage-f3-execution-recovery-acceptance.mjs) (commit `a12c294`, the exact harness that produced the evidence).
- Evidence log (local): `%TEMP%\opencode\slice1-lab-run5.log` — 26 `PASS [n]` checks, harness **exit 0**, real windows, disposable state folders.
- Runtime used: the pinned synthetic Node worker (`EXPECTED_NODE_SHA256`, v26.13.1) via the live workspace `javascript` runtime; descendant spawn (`spawnDescendant`) exercised kill-on-close containment with proven zero remaining processes.

### Window A — in-session UNKNOWN paths resolve with kind A evidence (checks 1–13)

Timeout with descendant termination → in-session UNKNOWN + `recoveryRequired`; the durable witness row persisted pre-resume and was finalized with proven quiescence (`exited_at` set, `quiescence_proven = 1`, `remaining_active_processes = 0`, `exit_code` ≠ 259). Unconfirmed resolution refused; revoked-`execute_runtime` resolution refused and re-issued; operator-confirmed resolution minted `job_object_quiescence_witness` with a 64-hex digest; the append-only `execution_recovery_resolutions` row is single-shot (replay refused); the historical `unknown` lifecycle is preserved; live cancellation produced a second UNKNOWN that also resolved; a fresh workspace execution dispatched afterwards and `execution_status` reported `recoveryBlocked = false`.

### Window B — Studio OS-crash mid-dispatch resolves with kind B evidence (checks 14–26)

A 30 s `sleep` execution was dispatched; the witness row was polled **before the crash** (unfinalized, root identity persisted, run `running` with `dispatch_intent = 1`) — the crash-window premise of pre-resume persistence. Studio was SIGKILLed; the contained node worker was reaped by the Job Object kill-on-close (OS liveness verified). On restart against the identical disposable state: startup reconciliation marked the run `unknown` / `recovery_required = 1`; `execution_status` reported `recoveryBlocked = true`; unconfirmed resolution was refused; the operator-confirmed resolution OS-verified the persisted identity (`os_kernel_process_exit_verified`) and minted the digest bound to `wexit=none`; the witness row stayed unfinalized with a `NULL` exit code (no fabricated evidence); replay was refused; and a fresh workspace execution dispatched afterwards.

### Lab mechanics (fail-safe)

No lab flip was required: the run used only already-live production constants. Restoration proof: `git status` after the run shows zero tracked-file modifications; `EXTERNAL_BATCH_ENABLED = false` (`external_batch.rs:16`) and `PYTHON_WORKSPACE_EXECUTION_ENABLED = true` (`runtime_consent.rs:1491`) are unchanged. Harness iterations before the passing run were harness-only fixes (statement-level `setReadBigInts` for the `> Number.MAX_SAFE_INTEGER` `creation_time_100ns`; crash-run `timeoutMs` clamped to 30000) — no product code changed after Commit A (`55fb310`).

## 3. Verification ledger

- `cargo fmt` — clean (both touched crates; `cargo fmt --all --check` also passed inside every full gate attempt).
- `cargo clippy --workspace --all-targets -- -D warnings` — passed inside all three full gate attempts.
- `migration_0016_tests` — 3/3 (also green inside full-gate attempt 2's workspace phase).
- Studio bin suite — all 59 tests pass; two pre-existing build-state tests flaked once across full-suite runs under load and passed in isolation each time.
- Full `verify.ps1` — three attempts (2026-12-29): every phase passed (pnpm lint/typecheck/test/build, contracts, dotnet restore/build `-warnaserror`, protocol tests, `tauri build --no-bundle`, desktop smoke, `desktop-ui.mjs`, `desktop-mock.mjs`, `cargo fmt --all --check`, workspace clippy), but the workspace test phase stopped at the pre-existing `stage_f_csharp_build_service_lifecycle_denials_and_diagnostics` real-MSBuild test (`crates/execution-manager/tests/csharp_build_feasibility_tests.rs:434`/`:411`, unchanged since Stage F1 `db393af`): its 1.5 s cold-MSBuild budgets (`--disable-build-servers -m:1`, empty `NUGET_PACKAGES`) time out under suite load on the current host, yielding `unknown`. The test passes in isolation (3/3 attempts). This is a pre-existing environment-sensitivity, unrelated to this slice's diff; no test, gate, or security configuration was altered to force a green run.

## 4. Remaining for F3 sign-off

- Slice F3-R1: batch qualification (`EXTERNAL_BATCH_ENABLED` lab-flip pattern) — `resolve_external_batch_recovery` requires all linked execution recoveries resolved first, which F3-R0 now provides; the pre-hardening F3 harness (45-entry-ACL era) is to be rewritten in F3-R1.
- Operator formal F1 sign-off remains pending; ADR-044 remains proposed/unapproved; native gates `NQ-03b`/`NQ-07`/`NQ-08` remain open.
- The full `verify.ps1` green run should be re-attempted on a quiet host (see §3); the build-test budget re-calibration is a separate operator-approved change.
