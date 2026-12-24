# Phase 5 — Stage F1-R6 Final Test Isolation & Packaged Release Qualification

- **Status:** **F1-R6 CONDITIONAL PASS &mdash; OPERATOR TESTING REQUIRED.** Regression stabilization, full requalification, package regeneration with established provenance and extraction validation are complete in the coding-agent environment. The packaged desktop acceptance and the packaged watchdog negatives are **PENDING OPERATOR EXECUTION** (section 7): a release build uses a fixed application data directory by design, so they cannot run in isolation here. Exact commands are in section 10.
- **Update 2026-12-24:** packaged desktop acceptance and packaged watchdog negatives **PASSED** (section 12). The status above, and sections 7, 10 and 11, record the position on 2026-12-19. F1 is still not signed off: exact-commit clean-checkout verification is pending.
- **Date:** 2026-12-19
- **Base Git HEAD:** `afb41ee807a8fb4024e6cfee50bf812eb2386f0b` (dirty working tree; no `git add`, commit, reset, clean or push was performed)
- **Operator decisions for this stage:** (1) remediate the `BUILD_STATE` test-isolation race before final release qualification — approved; (2) proceed with packaged-release qualification after regression stabilization, with independent executable and distributable fingerprints — approved; (3) checkpoint commit, push, F1 sign-off, Phase 5 completion, F2/F3 implementation — not authorized.
- **ADR:** [ADR-046](adr/ADR-046.md) (`Accepted (F1-R5 Production Implementation)`), [ADR-045](adr/ADR-045.md) (`Accepted`), [ADR-044](adr/ADR-044.md) (remains `Proposed`)
- **Preserved boundaries, re-verified after the change:** main-window ACL **47** entries; migrations `0012` and `0013` untouched; `NETCOREDBG_DEBUGGER_ENABLED = false`, `DEBUGPY_DEBUGGER_ENABLED = false`, `EXTERNAL_BATCH_ENABLED = false` (F2/F3 disabled); `Cargo.lock` untouched (mtime 2026-12-15 05:10:48, `--locked` everywhere); zero CorelDRAW/COM/VBA/GMS contact; zero generated assembly execution. **G5 remains OPEN, F1 remains NOT SIGNED OFF, Phase 5 remains IN PROGRESS.**
- **Environment:** coding-agent shell on the Windows host (12 logical processors). Rust 1.100.1 pinned toolchain (installed 2026-11-29), one MSVC toolset (14.44.35207), Windows SDKs 10.0.26100.0 and 10.0.28000.0 installed. Latencies are host-specific.

## 1. Race Root Cause
- **Symptom:** intermittent failure of `f1_command_path_deadline_and_expired_preview_are_durable` with `Build preview missing or already consumed.` at the `unwrap` of its timeout build (observed twice in eleven Studio suite runs during F1-R5, section 6.6.1 of [PHASE_05_F1R5_WATCHDOG_VERIFICATION.md](PHASE_05_F1R5_WATCHDOG_VERIFICATION.md)).
- **Mechanism:** each test opens an independent `Store`, but every test calls production functions that mutate the one process-global `BUILD_STATE`. `ensure_no_unresolved_build_recovery` (`apps/studio/src-tauri/src/build_commands.rs:428–432`) and `build_workspace_resolve_recovery_inner` (`:1116–1120`) clear every pending preview. When test A holds a freshly issued preview between its `build_workspace_preview_inner` and `build_workspace_run_inner` calls and test B trips or resolves an incident, A's preview is erased and A's `build_workspace_run_inner` fails at the preview lookup (`:549–556`).
- **Sharing set:** the complete set is the `tests` module of `build_commands.rs`. No other file references `BUILD_STATE` or the build command internals. Four tests write through production invalidation (`fresh`, `deadline`, `cancel`, R4); any of the six could be the victim.
- **Reproduction on the final test code without the lock:** 1 of 6 runs, identical signature (section 4.2).

## 2. Production Ownership Analysis (Why Global Invalidation Is Correct in Production)
1. **One process hosts one workspace.** `WORKSPACE` (`"studio-local"`) and `BROKER_ACTOR` (`"studio-broker"`) are compile-time constants (`apps/studio/src-tauri/src/main.rs:28–29`) and `main` manages a single `Studio` (`main.rs:308`). Every preview stored in `BUILD_STATE` is issued for exactly those constants, and `build_workspace_run_inner` refuses a preview that does not match them (`build_commands.rs:558–564`). The set of previews in `BUILD_STATE` is therefore exactly the set of previews of the single workspace: clearing all of them **is** workspace-wide invalidation. A second workspace whose previews could be wrongly discarded cannot exist in the process.
2. **Fail-closed invariant.** A recovery incident (timeout, cancellation after dispatch, unproven quiescence, interrupted run) must retire every authorization issued before it. The code guarantees that without relying on when the incident is observed: the run path re-checks the incident before consuming a preview (`:538` precedes `:549`) and refuses with `Build blocked until unresolved build recovery is reconciled.`; the preview path refuses likewise (`:465`); and resolution, the only exit from `recovery_required`, clears as well (`:1116–1120`). Lazy clearing on observation plus clearing at resolution covers the whole interval; the window before the next observation is harmless because dispatch is refused first.
3. **No lock is held across an `.await`.** All eight production lock scopes (`:429`, `:498`, `:549`, `:628`, `:670`, `:769`, `:997`, `:1117`) are short synchronous blocks.
4. **What production never has, and tests do:** N independent stores sharing one `BUILD_STATE`. In that configuration one store's incident invalidates another store's preview, which is not workspace-wide invalidation but cross-workspace interference. That configuration exists only in the test module.

**Conclusion:** the defect is strictly test isolation. No production change is warranted, and none was made. Lines 1–1140 of `build_commands.rs` (everything through the `#[cfg(test)]` marker) hash to the same SHA-256 (`8225faba…`) before and after this session.

## 3. Test-Only Correction (`apps/studio/src-tauri/src/build_commands.rs`, test module only)
- **Independently owned state was not practical without production changes:** the production functions read the static `BUILD_STATE` directly, so a per-test state would require either refactoring production signatures or swapping the global around every call, and the swap itself needs the same serialization. The approved narrowly scoped test-only synchronization was therefore used.
- **Mechanism:** `BUILD_STATE_TEST_LOCK` (`:1214`), a test-only `tokio::sync::Mutex<()>`. `exclusive_build_state().await` (`:1252`) acquires it and returns `BuildStateTestGuard` (`:1243`), which holds it for the whole test body. On entry and in `Drop` (`:1245`) the shared `previews`, `preview_order` and `cancel_tokens` maps are restored (`reset_build_state`, `:1226`), restoration first and release second, including while a panic unwinds. A failing test can neither deadlock the others nor leak state into them. The mutex is not reentrant; each test acquires it once (the two multi-task tests acquire it inside their tasks).
- **Safety:** the lock is held across every `.await` of a test body, which is exactly what makes a preview→run pair atomic with respect to other tests; production never holds `BUILD_STATE` across an `.await`, so `reset_build_state` is uncontended; no build is still in flight when a run call returns (`build_workspace_run_inner` awaits the blocking build, `:651–667`). No global serialization of the suite, no ignored test, no retry, no sleep-based synchronization, no weakened assertion, no raised timeout.
- **Coverage:** all six existing tests that touch `BUILD_STATE` now run under the lock (`f1_command_path_fresh_build_escape_durable_outcomes_replay_and_auth` `:1336`, `f1_command_path_deadline_and_expired_preview_are_durable` `:1535`, `f1_command_path_cancel_restart_reconciliation_and_recovery_blocking` `:1668`, `f1_r3_status_auth_cross_workspace_and_recovery_denials` `:1880`, `f1_r4_actual_inflight_os_crash_restart_recovery_and_fresh_rebuild` `:1957`, `f1_r5_dual_process_crash_fails_closed_and_watchdog_binary_matches_pinned_sha256` `:2174`); five of them were also moved onto `run_disposable_test` so their state directory and SQLite pool are released on both the success and the failure path. Every assertion of those tests is unchanged. Concurrent operations inside individual tests are preserved (the cancel test's spawned cancel task against an in-flight build, the R4 external owner process, the new two-task test).
- **New regression tests:**
  - `build_state_recovery_invalidates_previews_and_previews_stay_single_use` (`:2280`), one store: a consumed preview cannot be replayed; an expired preview is refused with `Build authorization/preview has expired.`, stays consumed and never reaches dispatch; an unresolved incident refuses a pre-incident build with `Build blocked until unresolved build recovery is reconciled.` and leaves no run row; the pre-incident preview is dropped and is not revived by verified clearance; the historical `unknown` outcome is preserved after `pre_spawn_no_worker_dispatched` clearance; a fresh build succeeds afterwards.
  - `build_state_test_lock_keeps_a_pending_preview_across_another_test_s_incident` (`:2442`), two stores, two concurrent tasks under the real lock: the second test cannot trip its incident while the first holds the state; the first test's pending preview is consumed successfully; the order is `a-acquired, a-done, b-acquired`; the next test starts from pristine state.
  - `build_state_test_lock_is_released_and_state_restored_after_a_panicking_test` (`:2575`): a task that panics while holding the state releases the lock and leaves `previews`, `preview_order` and `cancel_tokens` empty; the production path works for the next test. Its log contains one expected `panicked at` line under `--nocapture`.

## 4. Regression Evidence (Every Attempt, No Retries)
All runs are in the coding-agent shell; times are local (+05:30). Nothing was retried: a failed attempt is recorded as failed.

### 4.1 Development iterations (before the sources were frozen)
| # | Check | Result |
| --- | --- | --- |
| A | First compile of the new tests | **cargo exit 101** &mdash; compile error in the new panic-path test (`proj_id` moved into a spawned task and used afterwards, E0382 at `build_commands.rs:2637`). Fixed by cloning before the spawn. |
| B | `build_commands::tests`, first complete run (9 tests) | 9 passed, 0 failed, 0 ignored in 42.29 s; exit 0; 175 s including a 2 m 09 s compile of the test profile |
| C | Doc-comment accuracy | The `isolated_build_test` comment claimed to be the prologue of *every* test; it is not used by the two multi-task tests. Corrected before freezing. Production prefix unchanged; the test module differs by the three comment lines only. |
| D | Recorded sequence on the previous frozen file | Stopped by the agent after two runs (fmt, clippy and runs 1&ndash;2 had passed) to apply C. Logs are kept as `aborted_attempt/`. The four state directories of the tests in flight were removed; the sequence was restarted from scratch on the final file. |

### 4.2 Mutation check (evidence that the new tests detect the race; not a qualification run)
A faithful pre-fix mutant (no lock, no entry/exit reset; file SHA-256 `929cc111&hellip;`) was installed temporarily, exercised, and the frozen file restored and hash-verified afterwards.
- **New isolation test alone:** FAILED as designed in 0.51 s with `another test's recovery incident ran while this test holds BUILD_STATE` (`build_commands.rs:2541`).
- **Original six tests without the lock, six runs:** run 1 passed; **run 2 FAILED 5/6** &mdash; `f1_command_path_deadline_and_expired_preview_are_durable` at `build_commands.rs:1616`: `"Build preview missing or already consumed."`, the original signature; runs 3&ndash;6 passed.
- A first attempt passed `--skip` before `--`; cargo rejected the invocation (`unexpected argument '--skip'`), so those six lines record an invalid invocation rather than a test result. The log is kept.
- The mutation check ran on the first frozen file; the final file differs only by the comment of 4.1-C.

### 4.3 Recorded sequence on the final frozen sources
Frozen file: `apps/studio/src-tauri/src/build_commands.rs` SHA-256 `72ed314265e8775b919862db9bf84ec8d9bb209f1485dad6a7d1eb1ae5a3bfa0`, HEAD `afb41ee&hellip;`.

| Step | Start | Exit | Wall | Result |
| --- | --- | ---: | ---: | --- |
| 1 `cargo fmt --all --check` | 06:31:43 | 0 | 0 s | clean |
| 2 `cargo clippy --locked --workspace --all-targets -- -D warnings` | 06:31:44 | 0 | 5 s | 0 warnings |

Step 3 &mdash; `cargo test --locked -p macrovix-studio --bin macrovix-studio build_commands::tests`, normal concurrency, ten consecutive runs:

| Run | Start | Exit | Wall | Test | Passed / failed / ignored | Leaked dirs / procs |
| --- | --- | ---: | ---: | ---: | --- | --- |
| 1 | 06:31:50 | 0 | 62 s (incl. compile) | 38.41 s | 9 / 0 / 0 | 0 / 0 |
| 2 | 06:32:52 | 0 | 40 s | 38.17 s | 9 / 0 / 0 | 0 / 0 |
| 3 | 06:33:32 | 0 | 38 s | 37.34 s | 9 / 0 / 0 | 0 / 0 |
| 4 | 06:34:11 | 0 | 39 s | 37.91 s | 9 / 0 / 0 | 0 / 0 |
| 5 | 06:34:50 | 0 | 39 s | 37.65 s | 9 / 0 / 0 | 0 / 0 |
| 6 | 06:35:30 | 0 | 38 s | 37.56 s | 9 / 0 / 0 | 0 / 0 |
| 7 | 06:36:08 | 0 | 38 s | 37.10 s | 9 / 0 / 0 | 0 / 0 |
| 8 | 06:36:47 | 0 | 38 s | 37.59 s | 9 / 0 / 0 | 0 / 0 |
| 9 | 06:37:26 | 0 | 37 s | 36.83 s | 9 / 0 / 0 | 0 / 0 |
| 10 | 06:38:04 | 0 | 37 s | 36.57 s | 9 / 0 / 0 | 0 / 0 |

Step 4 &mdash; `cargo test --locked -p macrovix-studio`, normal concurrency, three consecutive runs:

| Run | Start | Exit | Wall | Unit tests | Integration | Leaked dirs / procs |
| --- | --- | ---: | ---: | --- | --- | --- |
| 1 | 06:38:42 | 0 | 144 s (incl. build) | 51 / 0 / 0 in 66.33 s | 1 / 0 / 0 in 11.16 s | 5 / 0 |
| 2 | 06:41:06 | 0 | 78 s | 51 / 0 / 0 in 65.00 s | 1 / 0 / 0 in 11.11 s | 10 / 0 |
| 3 | 06:42:24 | 0 | 77 s | 51 / 0 / 0 in 65.20 s | 1 / 0 / 0 in 11.24 s | 15 / 0 |

Step 5 &mdash; `cargo test --locked --workspace`: start 06:43:42, exit 0, 399 s, **363 passed, 0 failed, 12 ignored** (F1-R5 recorded 360; the difference is exactly the three new tests). No `FAILED` or `panicked at` text in the log. The ignored set is the pre-existing .NET bridge/host- and environment-gated set.

Step 6 &mdash; `git diff --check`: start 06:50:22, exit 0, no finding (only Git's LF/CRLF conversion warnings for pre-existing working-copy files).

Step 7 &mdash; `pwsh -NoProfile -File scripts/verify.ps1` (the repository's own hardened verification, detached launcher): start 06:55:28, **exit 0 in 971 s (16 m 11 s)**. Every stage passed: toolchain doctor (Node v26.13.1, pnpm 12.23.0, .NET SDK 10.0.404, rustc/cargo 1.100.1, Build Tools 17.14.37906.3, SDK 10.0.26100.0, WebView2 159.0.4402.55); frozen-lockfile pnpm install, lint, typecheck, Studio frontend tests 45/45; contract fixtures; .NET restore/build/tests; `tauri build --no-bundle`; release desktop smoke; production WebView2 UI smoke; mock-connected UI smoke; API metadata exporter; and under vcvars fmt, Clippy `-D warnings`, workspace **363 passed / 0 failed / 12 ignored**, IPC integration tests **10 passed / 0 failed** (2 filtered out, 15.85 s). No `FAILED`, `error:` or `panicked at` text in the log. No new tracked or untracked file was produced.

### 4.4 Leak and residue checks
After each of the ten `build_commands` runs: 0 leaked state directories, 0 leaked processes (the nine tests now release their directory and SQLite pool on both paths; before F1-R5 they left directories on every run).
- Each complete Studio suite run still leaves **5 state directories** (`macrovix_exec_cmd_*`, tags `auth` &times; 2, `stagec`, `staged`, `stagee`) from the Stage A/C/D/E execution tests in `execution_commands.rs`. This is the pre-existing residue of F1-R5 section 6.6.3, outside this task's scope and unchanged. 25 such directories were created by this session's runs and were removed afterwards.
- Completed builds retain their output staging directories under `%TEMP%\macrovix-stagef1-build` by design (`csharp_build.rs`: cleanup only when `lifecycle != "completed"`), about six per Studio suite run. 137 created by this session's runs were removed afterwards.
- No helper, watchdog, Studio or stray `dotnet` process survived any recorded run.

## 5. Artifact Fingerprints (Recorded Independently; All Times UTC)
| Artifact | Bytes | SHA-256 | Last write |
| --- | ---: | --- | --- |
| **Selected archive** `target\release\distributable\MacroVix-Studio-0.1.0-win64.zip` (regenerated in F1-R6) | 10763040 | `43356E8539501156096A34750351EF103EDE9A58758DFB9F80B3B0915545A6E9` | 2026-12-19T01:43:17Z |
| Studio extracted from the selected archive | 21305344 | `DB60F6234070462008C7820C11B74A049991C7DD22968541161972E2873E43CE` | entry 2026-12-19T01:27:46Z |
| Watchdog extracted from the selected archive | 3222528 | `63E7840B51ABB65DA888143F1E40D7DBC282A8CE2397CEFF1B4C59AC829085D8` | entry 2026-12-15T02:54:34Z |
| Loose `target\release\macrovix-studio.exe` (built by this session's `verify.ps1`) | 21305344 | `DB60F6234070462008C7820C11B74A049991C7DD22968541161972E2873E43CE` | 2026-12-19T01:27:46.8933510Z |
| Loose `target\release\macrovix-job-watchdog.exe` (sidecar copied by `build.rs`) | 3222528 | `63E7840B51ABB65DA888143F1E40D7DBC282A8CE2397CEFF1B4C59AC829085D8` | 2026-12-15T02:54:35.5550695Z |
| Independent watchdog rebuild from the frozen sources, separate target directory (evidence only) | 3222528 | `FFA689EB385B83B330C46B77C9306C800C8AD6D0A8E0AFBAD00732517EC2D014` | 2026-12-19T01:21:53Z |
| Loose Studio at session start, built by F1-R5's `verify.ps1` &mdash; **superseded** | 21305344 | `7385329FBE3600890ECC8A7812B04CABB4C11A8F396E8FE66794CD1D0F535F37` | 2026-12-18T23:55:44.6148655Z |
| **SUPERSEDED archive** of F1-R5 section 4, preserved unchanged at `target\release\distributable\superseded-20261219-071315\MacroVix-Studio-0.1.0-win64.zip` | 10406592 | `83528E73569ED6BFC8D66EAAB4ACB5C44FED73AC5B777AF8E10ECC1B6FCAE0E9` | 2026-12-15T02:28:18.2642303Z |
| Studio inside the superseded archive &mdash; **SUPERSEDED** | 21305344 | `6B5AB3D2105EE9CAA6C908546A5F7381F1BE6BE64B8BF2BDB555F53707F6AC3E` | 2026-12-15T02:27:36Z |
| Watchdog inside the superseded archive &mdash; **SUPERSEDED** | 3222016 | `9E8302E4D03A3CBD183D42CDD4BC71086F96EDFBEA3F9C3B898B75FB0AF6E33A` | 2026-12-15T02:24:57Z |

Selected archive inventory: exactly `macrovix-job-watchdog.exe` (3222528 bytes, CRC-32 `63908966`) and `macrovix-studio.exe` (21305344 bytes, CRC-32 `F49BF106`); nothing else. The extracted Studio contains the lowercase ASCII hash of the extracted watchdog and no other watchdog hash: the build-time pin (`EXPECTED_WATCHDOG_SHA256`) is intact and was not modified. The superseded pair was internally consistent in the same way (its Studio embedded `9e8302e4&hellip;`).

## 6. Package Provenance and Regeneration
**Method.** Executables were compared section by section after masking only what a linker may change between two builds of identical inputs (COFF time stamp, optional-header checksum, symbol-table pointer, resource and debug-directory time stamps, CodeView record). Two positive controls validate the method.

| Comparison | Header | Sections |
| --- | --- | --- |
| Release Studio, F1-R5's `verify.ps1` build (`7385329F&hellip;`) vs this session's (`DB60F623&hellip;`) | equal | all equal |
| Release watchdog, pipeline build of 2026-12-15 (`63E7840B&hellip;`) vs independent rebuild of 2026-12-19 (`FFA689EB&hellip;`) | equal | all equal |
| **Selected archive** Studio vs loose release Studio | equal | all equal (and byte-identical by SHA-256) |
| **Selected archive** watchdog vs loose release watchdog and vs independent rebuild | equal | all equal (byte-identical to the loose file) |
| Superseded archive Studio vs reproducible release build | differs | `.text .rdata .data .pdata .reloc` differ |
| Superseded archive watchdog vs reproducible build | differs | `.text .rdata .data .pdata .reloc` differ; 512 bytes smaller |

**Conclusions.**
1. The release build is reproducible from the frozen sources: the same pinned rustc 1.100.1 (installed 2026-11-29), the same `Cargo.lock`, two builds a week and two environments apart, identical in every section. This also proves, independently of reading the diff, that this session's test-only change did not alter the release binary.
2. **The provenance of the existing archive could not be established.** Its two executables match neither reproducible build, in any section, although the last modification of any production source (`crates/job-watchdog/src/main.rs`, `external_worker.rs`) precedes the archive's own link time stamps by 15 minutes and the toolchain and lock file are unchanged. The F1-R5 record states that this package was produced in a sandboxed coding-agent environment in which `scripts/verify.ps1` could not run; the cause of the difference was not determined. Source correspondence rested only on modification times, and the one direct test available contradicted it.
3. Per the operator's rule for that case, the archive was regenerated. The release Studio embeds the SHA-256 of the watchdog beside it (the packaging step refuses otherwise); the previous archive and its package directory were moved, unchanged and copy-verified, to `superseded-20261219-071315\` and to the evidence directory; byte-identical copies of the two release executables were staged in `target\release\distributable\MacroVix-Studio-0.1.0-win64\` and compressed into a new archive at the canonical path. Nothing was substituted inside any archive and no pin was changed. `target\` is git-ignored.
4. Packaging in this repository is a manual two-executable layout with no script (finding, section 10).

## 7. Packaged Desktop Qualification &mdash; PENDING OPERATOR EXECUTION
**Every attempt:**
| # | Attempt against the extracted release application | Result |
| --- | --- | --- |
| 1 | Extraction and validation of the selected archive into a fresh directory outside the repository | PASS: archive hash, inventory, both executable hashes, embedded pin, exactly two files |
| 2 | `stage-f1-recovery-acceptance.self-test.mjs` with `MACROVIX_STUDIO_EXE` set | **exit 0, `PASS stage-f1-recovery-acceptance self-test (8/8)`** (it launches no application). The agent's runner misreported it as failed by counting the self-test's own deliberate-failure output; a runner defect, not a test result |
| 3 | `stage-f1-csharp-build-acceptance.mjs` | exit 1 after 30 s: the project-files list never appeared |
| 4 | `stage-f1-recovery-acceptance.mjs` | exit 1 after 22 s: same step |
| 5 | Negative probe, missing watchdog | exit 1 after 24 s: same step |

**Root cause (not a product defect).** `apps/studio/src-tauri/src/main.rs:285–290`: only debug builds honor `MACROVIX_DATA_DIR`; **release builds always use the standard application data directory**, which `dirs-sys 0.5.0` resolves through `SHGetKnownFolderPath` (no environment variable can redirect it). The F1 stage acceptance scripts seed their grants into, and read crash witnesses from, a disposable database that a release build never opens. The diagnostic launch of the extracted release application showed the application itself healthy: it started from the extracted path, rendered the production WebView2 UI, answered IPC with no console or page error, and refused `workbench_create_project` with `The workbench write authorization is not active.` and build commands with `A live build_workspace grant is required.` &mdash; correct fail-closed behaviour without a grant. **The F1-R5 section 5 packaged-release procedure therefore cannot pass against any release build**; those scripts had only ever been run against the debug build.

**Side effects of attempts 3&ndash;5 on the operator's real profile: none.** The release application opened `%LOCALAPPDATA%\com.macrovix.studio\studio.sqlite3` but did not write to it (unchanged, 319488 bytes, 2026-12-15 05:46:31); no project was created, no build was dispatched, and WebView2 ran on the scripts' temporary profiles.

**What was confirmed on the extracted release application:** extracted Studio path launched; correct packaged watchdog selected is implied by construction (the watchdog sits beside the executable and the executable embeds its hash) but was **not** observed running, because no build could be dispatched. Readiness ordering, durable quiescence, crash reconciliation, recovery blocking, preserved history and the fresh rebuild **were not exercised on the package** and are not claimed.

**Handover (validated for correctness, not package acceptance).** Two standalone scripts were written and validated against the debug executable in a disposable data directory &mdash; the same code path and assertions, with the application's real data directory as a parameter:
- `release-acceptance.mjs`: Part A mirrors the C# build acceptance (**21/21**), Part B the crash/restart recovery acceptance (**16/16**); exit 0; durable rows read back (`build_watchdog_quiescence`: `restore`/`live_job_object` and `compile`/`watchdog_job_object`, `active_processes: 0`; resolution `job_object_quiescence_witness` via `windows_job_object_watchdog`). Development attempts, all fixed before the passing run: a missing null guard in cleanup; a witness query that had lost its `JOIN`; and the UI's fixed project name, which the broker refuses a second time (`workbench_commands.rs:349–367`), so the script now creates uniquely named projects through the broker and lets the application open them at startup.
- `negative-watchdog.mjs`: **18/18**, exit 0. Missing watchdog (removed from a disposable copy): build refused with `Failed to configure Job Object watchdog for asset preparation.`, run recorded `failed`, `recovery_required: 0`, no witness, workspace unblocked. Tampered watchdog (one DOS-stub byte flipped in a disposable copy): build refused with `Failed to spawn contained dotnet restore worker.`, run recorded `unknown`, `recovery_required: 1`, no witness, status `ready_for_verification`, and an operator resolution succeeds on `pre_spawn_no_worker_dispatched`. The specific hash-mismatch text is deliberately not surfaced at the command boundary (`csharp_build.rs:597–598`, `:613`); it is asserted by the Rust test below.
- `monitor.mjs`: read-only recorder of which `macrovix-studio.exe` / `macrovix-job-watchdog.exe` images run (path, parent, creation time, image hash) and of the durable build rows.

These runs are **debug-build evidence about the scripts only** and are not substituted for packaged release acceptance.

## 8. Negative Watchdog Qualification
- **Approved Rust tests** (`cargo test --locked -p macrovix-execution-manager --test job_watchdog_production_tests`, explicit run): **4 passed, 0 failed** in 6.26 s &mdash; `missing_watchdog_executable_fails_closed_before_worker_resume`, `tampered_watchdog_sha256_is_rejected_before_worker_resume`, `watchdog_crash_during_execution_aborts_worker_containment`, `production_watchdog_binds_before_resume_and_proves_quiescence`. Also included in the workspace run and in `verify.ps1`.
- **Packaged level:** not executed on the package (section 7). Script validated, operator command in section 10.

## 9. Files Changed by This Session
| File | Change |
| --- | --- |
| `apps/studio/src-tauri/src/build_commands.rs` | Test module only (+501 lines after rustfmt): `BUILD_STATE_TEST_LOCK`, `BuildStateTestGuard`, `reset_build_state`, `isolated_build_test`, fixtures; six tests converted; three regression tests added. Lines 1&ndash;1140 byte-identical to the pre-session file (SHA-256 prefix `8225faba&hellip;`). |
| `docs/PHASE_05_F1R6_QUALIFICATION.md` | New (this document) |
| `docs/PHASE_05_F1R5_WATCHDOG_VERIFICATION.md` | Addendum, fingerprints, procedure and findings annotated for F1-R6 |
| `target\release\distributable\` (git-ignored) | New archive and package directory; previous ones preserved under `superseded-20261219-071315\` |

No production source, ACL, migration, manifest, lock file, dependency, script under `scripts/` or e2e script was changed. Working tree: 39 modified (as at session start), 26 untracked (25 + this document), 0 staged, HEAD `afb41ee&hellip;`. No `git add`, commit, reset, clean or push. The handover scripts live outside the repository at `C:\Users\Ketan\AppData\Local\Temp\macrovix_f1r6\tools\` together with every log quoted above (`..\logs\`).

## 10. Remaining Limitations and Operator Actions
**Gates pending operator execution (exact commands below):** packaged desktop acceptance (8/8 self-test, 37 checks), packaged missing/tampered watchdog negatives (17 checks with the 2026-12-24 rewrite), and confirmation that the watchdog image that runs is the one inside the extracted directory.

**Decisions for the operator:**
1. **Release qualification data isolation.** The documented packaged-release procedure is unusable against a release build. Either adopt the procedure below (real data directory with backup/restore) as the official one, or approve a production change that gives release builds a supported, consented way to run against a disposable directory. `stage-f1-csharp-build-acceptance.mjs` and `stage-f1-recovery-acceptance.mjs` remain valid for debug builds only and must not be pointed at a release executable.
2. **The superseded archive `83528E73&hellip;` must not be shipped.** Its binaries are not the output of the approved sources under the pinned toolchain as far as can be tested; the cause is undetermined. It is preserved for forensics.
3. **Packaging is manual.** A scripted, hash-verifying packaging step should be added (needs approval).

**Observations outside this task's scope (no change made):** the UI's New Project button uses a fixed name and the broker refuses a second project of that name; five Stage A/C/D/E execution tests leak a state directory per suite run; completed builds retain their output staging directory by design; a tampered watchdog is recorded conservatively as `unknown` with recovery required although no worker was dispatched (it is resolvable on pre-spawn evidence).

**Operator commands** (PowerShell 7, repository root, Studio closed; `$LASTEXITCODE` 0 and the quoted PASS line are required at each step). **Updated 2026-12-24:** the original Temp scripts were unavailable and were rewritten in `tools/release-qualification/` (see its README for requirements). The rewrite has not been run against a Studio executable, and its negative script has 17 checks, not the 18 recorded in section 7.
```powershell
$ErrorActionPreference = 'Stop'
$tools = 'tools\release-qualification'   # monitor.mjs, release-acceptance.mjs, negative-watchdog.mjs

# 1. Selected archive: extract into a fresh directory and validate it.
$zip = Join-Path (Get-Location) 'target\release\distributable\MacroVix-Studio-0.1.0-win64.zip'
if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne '43356E8539501156096A34750351EF103EDE9A58758DFB9F80B3B0915545A6E9') { throw 'Archive SHA-256 mismatch' }
$installDir = Join-Path $env:TEMP ("MacroVix-F1R6-Package-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
Expand-Archive -LiteralPath $zip -DestinationPath $installDir
$exe = Join-Path $installDir 'macrovix-studio.exe'
$watchdog = Join-Path $installDir 'macrovix-job-watchdog.exe'
if ((Get-FileHash $exe -Algorithm SHA256).Hash -ne 'DB60F6234070462008C7820C11B74A049991C7DD22968541161972E2873E43CE') { throw 'Studio SHA-256 mismatch' }
if ((Get-FileHash $watchdog -Algorithm SHA256).Hash -ne '63E7840B51ABB65DA888143F1E40D7DBC282A8CE2397CEFF1B4C59AC829085D8') { throw 'Watchdog SHA-256 mismatch' }
if (-not [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($exe)).Contains('63e7840b51abb65da888143f1e40d7dbc282a8ce2397ceff1b4c59ac829085d8')) { throw 'Studio does not pin the packaged watchdog' }
if (@(Get-ChildItem $installDir -Recurse -File).Count -ne 2) { throw 'Unexpected package contents' }

# 2. Back up the real Studio data directory: a release build uses only that directory.
$data = Join-Path $env:LOCALAPPDATA 'com.macrovix.studio'
$backup = Join-Path $env:TEMP ("MacroVix-Studio-data-backup-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
Copy-Item -LiteralPath $data -Destination $backup -Recurse

# 3. Read-only evidence monitor: which images run, and the durable rows.
$monitorOut = Join-Path $env:TEMP ("MacroVix-F1R6-monitor-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
$monitor = Start-Process node -ArgumentList @("$tools\monitor.mjs", "$data\studio.sqlite3", $monitorOut, "$monitorOut\stop") -WindowStyle Hidden -PassThru

# 4. Acceptance against the EXTRACTED executable.
$previousExe = $env:MACROVIX_STUDIO_EXE
$previousData = $env:MACROVIX_APP_DATA_DIR
try {
  $env:MACROVIX_STUDIO_EXE = $exe
  $env:MACROVIX_APP_DATA_DIR = $data
  node apps/studio/e2e/stage-f1-recovery-acceptance.self-test.mjs
  if ($LASTEXITCODE -ne 0) { throw 'Recovery harness self-test failed' }                 # PASS stage-f1-recovery-acceptance self-test (8/8).
  node "$tools\release-acceptance.mjs" (Get-Location).Path
  if ($LASTEXITCODE -ne 0) { throw 'Packaged release acceptance failed' }                 # PASS packaged release acceptance (37 checks).
  node "$tools\negative-watchdog.mjs" (Get-Location).Path
  if ($LASTEXITCODE -ne 0) { throw 'Packaged watchdog negative qualification failed' }    # PASS packaged watchdog negative qualification (17 checks).
} finally {
  $env:MACROVIX_STUDIO_EXE = $previousExe
  $env:MACROVIX_APP_DATA_DIR = $previousData
  New-Item -ItemType File "$monitorOut\stop" -Force | Out-Null
  $monitor.WaitForExit(20000) | Out-Null
}
(Get-Content "$monitorOut\monitor_summary.json" -Raw | ConvertFrom-Json).processes |
  Where-Object name -eq 'macrovix-job-watchdog.exe' | Select-Object executablePath, sha256, parentPid
# Required: executablePath inside $installDir, sha256 63E7840B51ABB65DA888143F1E40D7DBC282A8CE2397CEFF1B4C59AC829085D8

# 5. Restore the real Studio state (the acceptance added projects, build history and recovery rows to it).
Remove-Item -LiteralPath $data -Recurse -Force
Copy-Item -LiteralPath $backup -Destination $data -Recurse
```
If `%LOCALAPPDATA%\com.macrovix.studio` does not exist yet, skip step 2 and delete `$data` at the end instead of restoring. The acceptance issues one-hour local grants itself and revokes them when it finishes.

## 11. Outcome
**F1-R6 CONDITIONAL PASS &mdash; OPERATOR TESTING REQUIRED.**

## 12. Packaged Qualification Results (2026-12-24)
Run by the operator on the Windows host `RL1`, which is not the machine that built the package, from branch `f1-qualification-scripts` at `db393af`, with the scripts in `tools/release-qualification/`.

| Check | Result |
| --- | --- |
| Archive SHA-256 against section 5 | match (the run aborts otherwise) |
| `stage-f1-recovery-acceptance.self-test.mjs` | `PASS` 8/8 (the two `RECOVERY ACCEPTANCE FAILED` blocks it prints are its deliberate failures) |
| `release-acceptance.mjs` | `PASS packaged release acceptance (37 checks).` |
| `negative-watchdog.mjs` | `PASS packaged watchdog negative qualification (17 checks).` |
| Watchdog images observed | 7 processes, all SHA-256 `63E7840B51ABB65DA888143F1E40D7DBC282A8CE2397CEFF1B4C59AC829085D8`; the listed paths were in the extracted package directory |
| Studio images observed | 7 processes, all SHA-256 `DB60F6234070462008C7820C11B74A049991C7DD22968541161972E2873E43CE` |

**Durable rows** (monitor record):
- Crash run: `unknown`, compile quiescence from `watchdog_job_object` with 0 active processes, resolved on `job_object_quiescence_witness`; the following fresh build `completed`.
- Missing watchdog: `failed`, no recovery required.
- Tampered watchdog: `unknown`, resolved on `pre_spawn_no_worker_dispatched`.

**Differences from sections 7 and 10:**
- The original handover scripts were unavailable. The rewritten negative script has 17 checks, not 18; the originals were not compared.
- `%LOCALAPPDATA%\com.macrovix.studio` did not exist on `RL1`, so there was no backup or restore; it was deleted after the run.
- Node 26.15.1 instead of the pinned 26.13.1. .NET SDK 10.0.404, `dotnet.exe` matching the pinned SHA-256.
- The grant helper was the existing `target\debug\examples\issue_local_grant.exe` of 2026-12-19; it was not rebuilt.

**Evidence** (git-ignored, local only): `smoke-artifacts/f1r6-packaged-20261224/` holds `monitor_summary.json` (SHA-256 `FCC5B9A90AC9D52F672BD343CC5BEFE7314A2150BCB903A3C66D9DC966283295`) and `recovery-blocked.png`. The console output was not saved to a file.

**Still open:** clean-checkout verification of the exact commit, then the operator's F1 sign-off decision.
