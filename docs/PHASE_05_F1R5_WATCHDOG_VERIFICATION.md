# Phase 5 — Stage F1-R5 Job Object Watchdog & Release Packaging Qualification

- **Status:** Security Audit Hardened, Standalone Release Package Built & Fingerprinted; Packaged Release Host E2E & Clean-Checkout Pending (**F1 NOT SIGNED OFF**, **Phase 5 IN PROGRESS**)
- **Date:** 2026-12-15
- **Addendum (2026-12-19):** Node.js recovery test reliability remediation — see section 6. Test-only change; no production code, ACL, migration, manifest or package was modified.
- **Addendum (2026-12-19, F1-R6):** see [PHASE_05_F1R6_QUALIFICATION.md](PHASE_05_F1R6_QUALIFICATION.md). The `BUILD_STATE` test-isolation race (6.6.1) is remediated test-only; the fingerprints in section 4 are **superseded** (the archive `83528E73…` did not reproduce from the frozen sources and was replaced by `43356E85…`); the section 5 procedure **cannot pass against a release build** and is replaced by the F1-R6 section 10 procedure.
- **Base Git HEAD:** `afb41ee807a8fb4024e6cfee50bf812eb2386f0b` (dirty working tree)
- **ADR:** [ADR-046](adr/ADR-046.md) (`Accepted (F1-R5 Production Implementation)`), extending [ADR-045](adr/ADR-045.md)
- **Preserved Boundaries:**
  - Main-window ACL remains **47** entries (`apps/studio/src-tauri/capabilities/main.json`).
  - Migration `0012_build_recovery_resolutions.sql` preserved unchanged; migration `0013_build_watchdog_quiescence.sql` added.
  - F2 (`NETCOREDBG_DEBUGGER_ENABLED = false`) and F3 (`EXTERNAL_BATCH_ENABLED = false`) remain disabled.
  - `ADR-044` remains `Proposed`. Zero CorelDRAW/COM/VBA/GMS contact. Zero compiled assembly execution.

## 1. Security Review & Hardening (G5)
During the final G5 security audit, two hardenings were identified and applied:
1. **Graceful shutdown quiescence invariant (`crates/job-watchdog/src/main.rs`)**: `ensure_job_quiescent_and_close` now verifies `QueryInformationJobObject(JobObjectBasicAccountingInformation)` `active_processes == 0` even when `{"shutdown":true}` arrives (terminating the Job Object and waiting for `active_processes == 0` before closing the Job handle if any process remains active). The watchdog can never abandon an active containment instance on a premature or spoofed shutdown signal.
2. **Mandatory watchdog SHA-256 (`crates/execution-manager/src/external_worker.rs`)**: `WatchdogConfig.expected_sha256` was tightened from `Option<String>` to a mandatory 64-hex-char `String`, eliminating any `None` hash-verification bypass path.

## 2. Operator-Provided Host Qualification (2026-12-15, Prior Binary Pair)
Recorded on the normal Windows host before the Task A security hardenings:
- Hardened `scripts/verify.ps1`: exit code `0` (frozen lockfile & supply-chain checks **PASS**)
- Rust workspace regression: **351 passed, 0 failed** (environment-dependent metadata dataset test ignored as reported by Cargo)
- Additional IPC integration: **10/10**
- Frontend protocol: **17/17**; Studio frontend: **45/45**
- Targeted C# feasibility, native containment & watchdog suites: **14/14**
- Recovery harness self-tests (`stage-f1-recovery-acceptance.self-test.mjs`): **8/8**
- Existing F1 C# desktop acceptance (`stage-f1-csharp-build-acceptance.mjs`): **21/21**, exit code `0`
- Watchdog-backed full desktop recovery acceptance (`stage-f1-recovery-acceptance.mjs`): **16/16**, independent OS exit code `0`
- Release desktop smoke, Production WebView2 smoke, Mock-connected desktop smoke: **PASS** (earlier Release Studio size `21305856` bytes; evidence `smoke-artifacts/desktop-smoke-20261215-071309.png`)

Because Task A subsequently modified `crates/job-watchdog/src/main.rs` and `crates/execution-manager/src/external_worker.rs`, the binaries were rebuilt and re-fingerprinted below. Host desktop acceptance must be repeated against the newly packaged release build (`MacroVix-Studio-0.1.0-win64`).

## 3. Coding-Agent Environment Verification (Post-Hardening)
- `cargo fmt --all --check`: **PASS**
- `cargo clippy --locked --workspace --all-targets -- -D warnings`: **PASS** (0 warnings)
- `cargo test --locked -p macrovix-job-watchdog -p macrovix-database`: **PASS** (`migration_0012_tests` **1/1**, `migration_0013_tests` **2/2**, `macrovix-job-watchdog` **3/3**)
- `cargo test --locked -p macrovix-execution-manager --test execution_tests --test job_watchdog_feasibility_tests --test job_watchdog_production_tests`: **PASS** (`execution_tests` **7/7**, `job_watchdog_feasibility_tests` **2/2**, `job_watchdog_production_tests` **4/4** including missing watchdog & mid-execution watchdog crash)
- `cargo test --locked -p macrovix-studio build_commands::tests`: **PASS** (**6/6**)
- `node --check apps/studio/e2e/stage-f1-csharp-build-acceptance.mjs` & `stage-f1-recovery-acceptance.mjs`: **PASS**
- `node apps/studio/e2e/stage-f1-recovery-acceptance.self-test.mjs`: **PASS** (**8/8**)
- `git diff --check`: **PASS**; `ACL_COUNT=47`
- Sandbox-blocked checks: `scripts/verify.ps1`, `csharp_build_feasibility_tests` (NTFS hard-link error 5), live WebView2 desktop launch (`127.0.0.1` CDP blocked).

## 4. Standalone Portable Release Package & Final Artifact Fingerprints
Package directory: `target\release\distributable\MacroVix-Studio-0.1.0-win64\` (contains only `macrovix-studio.exe` and `macrovix-job-watchdog.exe`; zero prototype helpers, zero `.pdb`, zero `.sqlite`).
Archive: `target\release\distributable\MacroVix-Studio-0.1.0-win64.zip` (`10406592` bytes, SHA-256 `83528E73569ED6BFC8D66EAAB4ACB5C44FED73AC5B777AF8E10ECC1B6FCAE0E9`).

| Artifact | Size (bytes) | SHA-256 | UTC Timestamp | Embedded Match |
| --- | ---: | --- | --- | --- |
| `target\debug\macrovix-studio.exe` | 27901952 | `C90293F794AD399C9A5AFEB8064AE065A1A51230AC25FF5D6FAAD2A480FCF18F` | `2026-12-15T02:20:52.9069477Z` | `DEBUG_EMBEDDED_MATCH=True` |
| `target\debug\macrovix-job-watchdog.exe` | 4510208 | `8018D0F6BE2D1B8B96CB42CD2D0192422D93D02A5CE3B986D7609F3CD770CCC9` | `2026-12-15T02:14:50.6797858Z` | Paired |
| `target\release\macrovix-studio.exe` | 21305344 | `6B5AB3D2105EE9CAA6C908546A5F7381F1BE6BE64B8BF2BDB555F53707F6AC3E` | `2026-12-15T02:27:36.3185991Z` | `RELEASE_EMBEDDED_MATCH=True` |
| `target\release\macrovix-job-watchdog.exe` | 3222016 | `9E8302E4D03A3CBD183D42CDD4BC71086F96EDFBEA3F9C3B898B75FB0AF6E33A` | `2026-12-15T02:24:57.6687137Z` | Paired |
| `MacroVix-Studio-0.1.0-win64.zip` | 10406592 | `83528E73569ED6BFC8D66EAAB4ACB5C44FED73AC5B777AF8E10ECC1B6FCAE0E9` | `2026-12-15T02:28:18.2642303Z` | `INSTALL_WATCHDOG_HASH_MATCH=True` |

> **SUPERSEDED (F1-R6, 2026-12-19).** Do not ship `83528E73…`. Its two executables differ in every section from a reproducible build of the frozen sources with the same pinned toolchain and lock file, so its provenance could not be established. The archive and its package directory are preserved unchanged under `target\release\distributable\superseded-20261219-071315\`. The selected archive is `MacroVix-Studio-0.1.0-win64.zip`, SHA-256 `43356E8539501156096A34750351EF103EDE9A58758DFB9F80B3B0915545A6E9` (Studio `DB60F623…`, watchdog `63E7840B…`); current fingerprints are in F1-R6 section 5.

## 5. Required Host Packaged-Release Qualification Procedure
> **SUPERSEDED (F1-R6, 2026-12-19).** The procedure below **cannot pass against a release build**: only debug builds honor `MACROVIX_DATA_DIR` (`apps/studio/src-tauri/src/main.rs:285–290`), so the two acceptance scripts seed their grants into, and read crash witnesses from, a database the release application never opens. Both scripts had only been run against the debug build. Use the F1-R6 section 10 procedure instead; the scripts remain valid for debug builds only.
```powershell
$installDir = Join-Path $env:TEMP "MacroVix-Install-Qual"
if (Test-Path $installDir) { Remove-Item -Recurse -Force $installDir }
Expand-Archive -Path "target\release\distributable\MacroVix-Studio-0.1.0-win64.zip" -DestinationPath $installDir -Force
$env:MACROVIX_STUDIO_EXE = Join-Path $installDir "macrovix-studio.exe"
pwsh -NoProfile -File scripts/verify.ps1
node apps/studio/e2e/stage-f1-csharp-build-acceptance.mjs
node apps/studio/e2e/stage-f1-recovery-acceptance.mjs
```

## 6. Node.js Recovery Test Reliability Remediation (2026-12-19, Coding-Agent Environment)

- **Scope:** test-only readiness synchronization for `execution_commands::tests::integrated_nodejs_durable_worker_recovery_and_fabricated_evidence_rejection` and the related owner-helper tests.
- **Boundaries re-verified after the change:** main-window ACL `47` entries; migrations `0012` and `0013` untouched; `NETCOREDBG_DEBUGGER_ENABLED = false` and `EXTERNAL_BATCH_ENABLED = false`; `ADR-044` remains `Proposed`; `Cargo.lock` untouched (`--locked` everywhere). **F1 remains NOT SIGNED OFF; Phase 5 remains IN PROGRESS.**
- **Host under test:** 12 logical processors, 16 GB RAM, shared with unrelated workloads (about 97% of physical memory in use during the run). Latencies below are host-specific.

### 6.1 Failure Record
| Item | Observation |
| --- | --- |
| Original failure | Post-hardening full workspace verification: panic at `apps/studio/src-tauri/src/execution_commands.rs:2838` — `Os { code: 2, kind: NotFound, message: "The system cannot find the file specified." }` |
| Operator isolated rerun (unmodified test) | Passed 1/1, 0 failed, 9.17 s, 1 test thread |
| Unmodified isolated reruns here | Passed, 8.85 s and 8.57 s |
| Unmodified Studio suite, normal concurrency, 5 runs | 4 runs 44/44 (69.60 / 66.58 / 68.69 / 66.94 s); run 5 **43/44** — a different test failed (see 6.6.1) |

### 6.2 Confirmed Root Cause: Delayed Owner-Helper Startup Under CPU Contention
`worker_owner_helper.exe` (unoptimized test profile) must complete `ContainedWorker::spawn_verified` before it can create the worker. That verification SHA-256-hashes the pinned `node.exe` (100,089,160 bytes; whole-file read plus a `to_vec()` copy). Measurements on the unmodified helper:

| Runtime | spawn → worker created | helper CPU consumed by then | worker → `ready.json` |
| --- | ---: | ---: | ---: |
| Node.js (3 probes) | 8,336 / 8,452 / 8,991 ms | 8,203 / 8,219 / 8,453 ms | 24 / 0 / 3 ms |
| .NET (3 probes) | 110 / 125 / 308 ms | ≤ 16 ms | 40 / 87 / 577 ms |

- Idle-host helper startup for Node.js: **7.99–11.41 s** across all probes; inside the concurrent unmodified Studio suite: **9.619 s** and **9.860 s** (readiness-file creation time minus helper creation time).
- The test's budget was 15 s, i.e. **under 1.8× headroom** over a purely CPU-bound startup. The .NET sibling uses the 167 KB `dotnet.exe` and sits near 1–6% of the same budget, which is why only the Node.js test failed.
- **Controlled reproduction (unmodified code):** test binary and a busy-loop process pinned to one logical core. One busy thread: passed in 16.27 s (readiness arrived just inside the budget). Two busy threads: **FAILED with the identical panic** at `execution_commands.rs:2838:76`, `finished in 17.34s`. Helper created 04:19:28.020 with 8.34 s kernel-reported CPU; `ready.json` published 04:19:49.822 (**21,802 ms after spawn**); `late_node.txt` written 04:19:50.341.

The helper was alive and healthy throughout and published late; the test read the not-yet-published file unconditionally. **Ruled out:** premature helper termination (no exit code was ever produced), temporary-directory collision (nanosecond-unique directories, no stale readiness file), readiness publication race (the file did not exist at read time), shared-fixture interference for this test, and a production execution regression (worker and descendant were created, then reaped by `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` in every probe; no leaked process after any passing run).

Secondary defects exposed by the reproduction: no helper exit detection or stdio capture, non-atomic readiness publication, and — on failure — a leaked helper, worker tree and directory.

### 6.3 Correction (Test-Only)
1. **Atomic publication:** `worker_owner_helper`, `f1_crash_owner_helper` and `job_owner_proto` now write a sibling temporary file and rename it over the readiness path, so a reader never observes an empty or partial file.
2. **Bounded, self-diagnosing wait** (`await_owner_helper_ready` / `await_helper_ready`): polls the child and the readiness file every 25 ms; a premature helper exit is reported with its **exit code and captured stdout/stderr**; an incomplete publication is tolerated; the JSON must be an object and required PID fields must be non-zero; readiness must carry the PID of the helper the test spawned; an expired deadline terminates the helper, reaps it and reports its exit state, output and **elapsed startup time**. Each test records its measured startup latency (`[nodejs-durable] owner helper ready after …`).
3. **Cleanup on success and failure:** the helper is killed when dropped, so its Job Object reaps the worker tree. `run_disposable_test` catches a panicking body, awaits `Pool::close()` for every registered SQLite pool (sqlx 0.9 closes connections only through `close().await`; a pool dropped while unwinding keeps `studio.sqlite3` open and the directory undeletable), removes the registered directories and only then resumes the panic so the harness still reports the failure. Directories now carry the process id as well as a nanosecond timestamp.
4. **Readiness budget:** raised from 15 s to **90 s** for `worker_owner_helper` only, justified by measurement: 8.0–11.4 s idle, 12.4–13.5 s inside the concurrent Studio suite, 29.6 s and 55.3 s when the helper shared one logical core with two and five busy threads (about 3.6× and 6.7× slower). 90 s keeps ≥ 1.6× headroom over the harshest observed contention and ≥ 7.9× over the idle worst case; the wait ends as soon as readiness is published, so passing runs are not slowed. The .NET, Python (5 s) and build/watchdog (15 s) paths keep their existing budgets with only the mechanism fixed.
5. **Security assertions preserved:** the Node.js recovery test still verifies actual pinned-Node worker execution, actual descendant creation, retained kernel handles with exact creation times, abrupt owner termination, signalled termination of both handles, durable recovery blocking (`UNKNOWN` preserved), fabricated-evidence rejection (`STILL_ACTIVE` witness refused), valid backend-minted recovery clearance and duplicate/replay refusal. No native qualification was replaced by a mock.

### 6.4 Changed-File Inventory (9 Files, All Test-Only)
| File | Change |
| --- | --- |
| `apps/studio/src-tauri/src/execution_commands.rs` | Readiness helpers, cleanup runner, unique directories, both recovery tests converted, 4 unit tests; test module made `pub(crate)` for reuse |
| `apps/studio/src-tauri/src/build_commands.rs` | R4 crash test uses the shared readiness wait and cleanup runner |
| `crates/execution-manager/tests/common/mod.rs` | **New** shared sync readiness helpers |
| `crates/execution-manager/tests/external_worker_tests.rs` | Readiness wait, 90 s budget, unique directories, 3 unit tests |
| `crates/execution-manager/tests/python_worker_tests.rs` | Readiness wait, cleanup |
| `crates/execution-manager/tests/job_watchdog_feasibility_tests.rs` | Readiness wait at both readiness sites, cleanup |
| `crates/execution-manager/examples/worker_owner_helper.rs` | Atomic readiness publication |
| `crates/execution-manager/examples/job_owner_proto.rs` | Atomic readiness publication |
| `apps/studio/src-tauri/examples/f1_crash_owner_helper.rs` | Atomic readiness publication |

### 6.5 Qualification Record (Every Attempt, No Retries)
| # | Check | Result |
| --- | --- | --- |
| 1 | Owner-helper readiness unit tests (Studio 4, execution-manager 3) | 7/7 passed |
| 2 | Failure-path cleanup probe (helper executable temporarily hidden, Node test forced to fail) | Before the cleanup runner: directory left behind. After: test fails as intended in 0.13 s, no leaked process, directory removed |
| 3 | Node recovery test isolated, 6 runs | **6/6 passed**; helper startup 8.839 / 8.503 / 8.114 / 8.003 / 8.039 / 7.989 s; test durations 8.15–9.13 s |
| 4 | Studio suite, normal concurrency, 2 runs | **48/48 and 1/1 integration, both runs** (77.16 s + 12.18 s; 79.50 s + 12.00 s); Node helper startup in-suite 12.438 s and 13.477 s; no leaked process, no leftover directory from the modified tests |
| 5 | `cargo test --locked --workspace` | **360 passed, 0 failed, 12 ignored**, exit 0, 5 m 56 s (7 of the 360 are the new tests; the ignored set is the pre-existing .NET bridge/host- and environment-gated set) |
| 6 | `cargo fmt --all --check` | clean |
| 7 | `cargo clippy --locked --workspace --all-targets -- -D warnings` | exit 0, 0 warnings |
| 8 | `scripts/verify.ps1` (hardened, PowerShell 7.7.1) | **exit 0 in 17 m 03 s** (05:22:52–05:39:54 +05:30). Every stage PASS: toolchain doctor; pnpm install (frozen lockfile), lint, typecheck, test (Studio frontend 45/45); contract fixtures; .NET restore/build (0 warnings) and protocol tests; `tauri build --no-bundle`; desktop smoke, production WebView2 UI smoke, mock-connected UI smoke; API metadata exporter; Rust segment under the pinned Build Tools — fmt, Clippy `-D warnings`, workspace **360 passed / 0 failed / 12 ignored**, IPC integration tests **10/10**. No failure text in the log and no new tracked or untracked file |
| 9 | Same contention that reproduced the original failure | Final build: 2 busy threads — passed, startup 20.7 s; 5 busy threads — passed, startup 39.6 s. No leaked process |

Rows 3–7 ran on the final sources built in the agent shell; `verify.ps1` rebuilt the same sources under the pinned Build Tools environment and row 9 used that rebuild.

Intermediate builds, recorded for completeness: the first corrected build (60 s budget) passed isolated 6/6 (startup 8.23–9.20 s), Studio suite run 1 (47/47 + 1/1) and the contention check (29.6 s and 55.3 s); its suite run 2 was **46/47** because of 6.6.1 (Node test passed, 10.67 s). Its drop-based directory guard was then shown ineffective on the failure path and replaced by the cleanup runner; the budget was raised to 90 s after the 55.3 s measurement.

Note for `--nocapture` runs: `disposable_test_runner_releases_resources_when_the_body_panics` intentionally panics inside the runner, so its log shows one expected `panicked at` line while the test passes.

### 6.6 Separate Findings (Not Remediated Here)
1. **Studio suite test-isolation race (pre-existing, unrelated to readiness).** *Remediated in F1-R6, test-only; see F1-R6 sections 2–4.* `ensure_no_unresolved_build_recovery` and `build_workspace_resolve_recovery_inner` call `st.previews.clear()` on the process-global `BUILD_STATE`. When one parallel build test resolves or trips a recovery, another test's freshly issued preview disappears and `f1_command_path_deadline_and_expired_preview_are_durable` fails with `Build preview missing or already consumed.` Observed twice in eleven Studio suite executions during this session (unmodified run 5 at 04:13:56; intermediate-build run 2 at 04:52:07) and in none of the four executions of the final sources. Clearing stale authorizations after a recovery incident is deliberate production behavior, so this is **not a production defect**; the recommended fix is a test-only mutex (or per-test state) for tests that use the in-process preview map.
2. **Release artifact fingerprints in section 4 no longer match `target\release`.** *Superseded again by F1-R6; current fingerprints are in F1-R6 section 5.* Before this session the release binaries had already been rebuilt (2026-12-15 08:24–08:26 +05:30): `macrovix-studio.exe` `8718B25D0C6319CE3C6953FF20DFAA0354D6234E680A419031D968E7A0261400`, `macrovix-job-watchdog.exe` `63E7840B51ABB65DA888143F1E40D7DBC282A8CE2397CEFF1B4C59AC829085D8`. This session's `verify.ps1` relinked `macrovix-studio.exe` again: **`7385329FBE3600890ECC8A7812B04CABB4C11A8F396E8FE66794CD1D0F535F37`**, 21,305,344 bytes, 2026-12-19 05:25:44 +05:30 (only test-only sources differ from the operator's last build). `macrovix-job-watchdog.exe` is unchanged and the archive still matches `83528E73…`.
3. **Temp-directory residue from other tests.** Several Studio tests leave `macrovix_exec_cmd_*` / `macrovix_build_cmd_*` directories under `%TEMP%` on every run (pools never closed, or `_dir` never removed). The three remediated tests now clean up on both paths; the rest are out of scope.
4. **Stale helper path.** `apps/studio/src-tauri/tests/durable_runtime_integration.rs` probes `target\debug\worker_owner_helper.exe` with a different argument protocol; that branch is never taken. Left unchanged.
5. **Observation only.** `sha256_hex_file` reads the whole executable and copies it before hashing (about 200 MB transient for `node.exe`). In optimized builds this is sub-second, so it is a performance characteristic, not a defect; no change made.

### 6.7 Remaining Qualification Requirements
- Latencies in 6.2 and 6.3.4 are specific to the loaded host used here. Repeat on the operator's host: isolated Node recovery test (≥ 5 runs), Studio suite (≥ 2 runs) and the workspace regression; compare recorded startup latencies with 6.2 and raise `OWNER_HELPER_READY_TIMEOUT` only with new measurements.
- Run the section 5 packaged-release procedure; `MacroVix-Studio-0.1.0-win64.zip` (`83528E73…`) is unchanged by this work, while `target\release\macrovix-studio.exe` was relinked (6.6.2). Re-fingerprint release binaries before the next package is cut.
- Decide on the 6.6.1 test-isolation fix before treating a green Studio suite as a release gate. *Done in F1-R6 (operator-approved, test-only).*
- No checkpoint commit was created and F1 was not signed off.
- *F1-R6 note: the section 5 packaged-release procedure was found to be unusable against a release build and is replaced by the F1-R6 section 10 procedure.*

### 6.8 Outcome
**NODE.JS RECOVERY REGRESSION VERIFIED — READY FOR PACKAGED RELEASE QUALIFICATION.** (Coding-agent environment. Host confirmation of the latencies and the section 5 packaged-release procedure remain outstanding, and the separate 6.6.1 race is unresolved.)
