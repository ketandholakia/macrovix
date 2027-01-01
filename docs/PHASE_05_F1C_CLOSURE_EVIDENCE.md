# Stage F1-C final closure evidence — 2026-12-13 / 2026-12-15

Phase 5 remains **IN PROGRESS — NOT COMPLETE**. Stage F1 controlled offline C# workspace builds and verified recovery ([ADR-045](adr/ADR-045.md)) are implemented, audited, and host-qualified on a dirty working tree based on `afb41ee807a8fb4024e6cfee50bf812eb2386f0b`. F1 remains **NOT SIGNED OFF** pending operator checkpoint commit approval and exact-commit clean-checkout qualification.

## 1. Operator-provided host qualification evidence (2026-12-14, distinct from sandbox)

Reported by the operator on the normal Windows host:
- `Test-VerifyEnv.ps1`: **PASS**, exit 0.
- Hardened `scripts/verify.ps1`: **PASS**, exit 0 (original PATH: 7,771 chars → constructed verification PATH: 309 chars, 10 entries; supply-chain policy verification: PASS).
- Protocol tests: **17/17**; Studio frontend tests: **45/45**.
- Rust workspace: **341 passed, 0 failed** (environment-dependent metadata dataset test ignored as reported by Cargo; not counted as passed).
- Additional IPC integration: **10/10**.
- Optimized release build, Production WebView2 desktop smoke, Mock-connected desktop smoke: **PASS**.
- Existing `apps/studio/e2e/stage-f1-csharp-build-acceptance.mjs`: **21/21**.
- Operator-recorded dirty-tree Release binary: `21,157,376` bytes, SHA-256 `F895D4FFC039794CC9C9FA5ED1E0CB26022F4A650A6B2802B527EA1ECFCC8345`.
- Operator-recorded dirty-tree Debug binary: `27,693,056` bytes, SHA-256 `738FFCF16658D402FB61612C39191BC030B49EB22660A6B1BF47FC21ADB5EB3A`.

### Recovery E2E failure & remediation (2026-12-14)
- **Failure 1 (unhandled rejection)**: `node apps/studio/e2e/stage-f1-recovery-acceptance.mjs` passed checks 1–4 and then threw `page.evaluate: Target page, context or browser has been closed at stage-f1-recovery-acceptance.mjs:148:20` (Node 26.13.1 `unhandledRejection`), while PowerShell subsequently showed `$LASTEXITCODE = 0` without the final `PASS` marker.
  - *Fix*: Extracted [stage-f1-recovery-harness.mjs](../apps/studio/e2e/stage-f1-recovery-harness.mjs) (`createInFlightBuildTracker`, `runWithStrictExitCode`) to attach fulfillment/rejection handlers immediately, accept browser closure only when `intentionalTerminationInFlight === true`, and enforce nonzero `process.exitCode = 1`. Operator ran `stage-f1-recovery-acceptance.self-test.mjs` on the Windows host: **PASS 5/5**.
- **Failure 2 (premature compilation)**: On the subsequent live host run, `stage-f1-recovery-acceptance.mjs` passed checks 1–4 and then failed cleanly with `In-flight build completed prematurely before intentional crash` (`lifecycle: completed`, `cancelled: false`, `timedOut: false`, `recoveryRequired: false`) because the 2-line `Program.cs` compiled faster than the 50ms witness poll.
  - *Fix*: Reused the controlled 60,000-class C# compiler workload (`src/CrashWorkload.cs`, zero MSBuild targets, zero assembly execution) from `f1_command_path_deadline_and_expired_preview_are_durable`, added `waitForActiveCompileWitness` (`step = 'compile'`, 25ms poll) + `assertActiveWitnessForCrash`. Operator ran `stage-f1-recovery-acceptance.self-test.mjs` on the Windows host: **PASS 6/6**.
- **Failure 3 (active compile witness timeout & exit-code 0 discrepancy → confirmed 64-bit SQLite integer precision root cause)**:
  - *Diagnosis*: On the subsequent host rerun, syntax checks passed, `stage-f1-recovery-acceptance.self-test.mjs` passed **7/7**, `captureWitnessDiagnostics` generated the diagnostic JSON report cleanly, and the process exited with **actual exit code 1** as required. The diagnostic report confirmed the exact SQLite conversion error: `Value is too large to be represented as a JavaScript number: 134417609057255208` (Windows `FILETIME` `creation_time_100ns` exceeds `Number.MAX_SAFE_INTEGER`, causing `node:sqlite` `StatementSync` to throw during every witness poll).
  - *Fix*: Enabled `stmt.setReadBigInts(true)` on all witness/diagnostic SQLite queries in [stage-f1-recovery-acceptance.mjs](../apps/studio/e2e/stage-f1-recovery-acceptance.mjs), added `parseExactPid` (range-checked 32-bit DWORD → Number), `parseExactCreationTime` (`bigint` only, rejecting JS `Number`), and `jsonStringifyWithBigInt` (exact decimal string serialization) in [stage-f1-recovery-harness.mjs](../apps/studio/e2e/stage-f1-recovery-harness.mjs), and expanded [stage-f1-recovery-acceptance.self-test.mjs](../apps/studio/e2e/stage-f1-recovery-acceptance.self-test.mjs) to **8/8** (verified passing in sandbox) using a real disposable SQLite WAL database with `134417609057255208`, `134417609029758115`, and adjacent `134417609057255209`. Live WebView2 CDP execution of `stage-f1-recovery-acceptance.mjs` remains required on the Windows host.

- **Final 16/16 live desktop recovery & crash/restart pass (2026-12-15, operator-provided on Windows host)**:
  - Executed `node apps/studio/e2e/stage-f1-recovery-acceptance.mjs` via PowerShell `Start-Process` with independent exit-code verification: `PASS Stage F1 recovery & crash/restart acceptance (16 checks).`, actual OS exit code **0**.
  - Verified all 16 checks: disposable project creation, unblocked initial status, cross-workspace status denial, preview issuance, active durable compile witness observation, clean in-flight IPC interruption on `SIGKILL`, dispatched worker PID termination, startup reconciliation + Recovery Required banner, `recoveryBlocked=true` + historical `unknown` lifecycle, disabled Build action during recovery, stale preview replay refusal, unconfirmed recovery refusal, operator UI recovery clearance (`Verify and Resolve Recovery`), historical `unknown` preservation, fresh preview after recovery, and fresh controlled C# build `completed`.
  - Note on descendant quiescence: `stage-f1-recovery-acceptance.mjs` directly verifies termination of the dispatched `root_pid`; descendant quiescence is established by correlating that with `ContainedWorker`'s non-inheritable, no-breakaway `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` containment, `--disable-build-servers -m:1 -p:UseSharedCompilation=false`, staging lock-free cleanup, and the passing `execution_tests` (7/7) + `f1_r4_actual_inflight_os_crash_restart_recovery_and_fresh_rebuild` tests.

- Added [scripts/verify-env.ps1](../scripts/verify-env.ps1) (`New-DeterministicVerificationPath`, `Resolve-ToolDirectory`) and updated [scripts/verify.ps1](../scripts/verify.ps1) to construct a deduplicated, case-insensitive, minimal process-scoped `PATH` for `vcvarsall.bat` and `tauri build` without modifying User/Machine `PATH` and restoring `$env:PATH` in `finally`.
- Regression [tests/contract/Test-VerifyEnv.ps1](../tests/contract/Test-VerifyEnv.ps1): **PASS** (`original=9038 -> constructed=197 chars, 8 entries`, spaces preserved, duplicate Cargo entries deduplicated, missing executable throws actionable error, `vcvarsall.bat` initializes cleanly with `cargo.exe`, `dotnet.exe`, `link.exe`).

## 3. F1-C2 final recovery security audit findings

- Audited Job Object ownership (`HANDLE_FLAG_INHERIT = 0`, `KILL_ON_JOB_CLOSE`, no breakaway), `CREATE_SUSPENDED` + `ResumeThread` witness capture (`DbBuildProcessObserver`), `VerifiedBuildRecoveryEvidence` private construction boundary, `verify_process_identity_exited` (PID reuse & `ERROR_ACCESS_DENIED` fail-closed), atomic `record_build_recovery_resolution`, and startup reconciliation.
- **Findings fixed in [build_commands.rs](../apps/studio/src-tauri/src/build_commands.rs):**
  1. Ignored staging cleanup result (`let _ = safe_cleanup_build_staging(...)`) could allow recovery clearance if a descendant still held a file lock in `staging_root`. Now fails closed if `stg_path.exists()` and `safe_cleanup_build_staging` fails.
  2. Added an explicit active-task guard (`BUILD_STATE.cancel_tokens.contains_key(&request.build_id)`) in `build_workspace_resolve_recovery_inner` to prevent concurrent recovery against an in-flight build.

## 4. Independently reproduced F1-C5 regression & artifact results

| Command / Artifact | Result |
| --- | --- |
| `powershell -NoProfile -ExecutionPolicy Bypass -File tests/contract/Test-VerifyEnv.ps1` | **PASS** (9038 → 197 chars, `vcvarsall.bat` initialized) |
| `pnpm lint` / `pnpm typecheck` / `pnpm test` / `pnpm --filter @macrovix/studio build` | **PASS** (6/6 codegen, TS, 17/17 protocol + 45/45 Studio, Vite) |
| `dotnet build native/MacroVix.sln --no-restore -warnaserror -m:1 --disable-build-servers -v:minimal` & `MacroVix.Protocol.Tests` | **PASS** (0 warnings/errors) |
| `cargo fmt --all --check` & `cargo clippy --locked --workspace --all-targets -- -D warnings` | **PASS** |
| `cargo test --locked -p macrovix-database` | **PASS** (18/18, including `migration_0012_tests` 1/1) |
| `cargo test --locked -p macrovix-execution-manager --test execution_tests` | **PASS** (7/7) |
| `cargo test --locked -p macrovix-studio security_tests` | **PASS** (12/12, 47-entry ACL) |
| `cargo test --locked -p macrovix-studio build_commands::tests` | **PASS** (5/5) |
| `cargo build --locked --release -p macrovix-studio` | **PASS** (dirty-tree release build) |
| `node --check apps/studio/e2e/stage-f1-recovery-acceptance.mjs` | **PASS** |

- **Dirty-tree Release Executable:** `target/release/macrovix-studio.exe`, `21,157,376` bytes, SHA-256 `229F8A4B18E533DF23324FC03484B7D7F2CC022A4A8B3848295274BF663457E5`, built `2026-12-13T13:07:11.0757624Z`.
- **Dirty-tree Debug Executable:** `target/debug/macrovix-studio.exe`, `27,693,056` bytes, SHA-256 `1EF80740B178BA5E834F86C945D004BB71A4E1E0E29491D9A9D3022609F2A07A`.

## 5. Remaining host qualification steps

Run in an interactive Windows PowerShell 7.5+ host session before checkpoint commit and F1 sign-off:
```powershell
node --check apps/studio/e2e/stage-f1-recovery-harness.mjs
node --check apps/studio/e2e/stage-f1-recovery-acceptance.mjs
node apps/studio/e2e/stage-f1-recovery-acceptance.self-test.mjs
node apps/studio/e2e/stage-f1-recovery-acceptance.mjs
```
