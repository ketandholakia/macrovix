# Phase 5 — Stage F1-R7: packaged release qualification on the build host

Status: **F1-R7 PACKAGED HOST E2E PASS (2026-12-28); EXACT-COMMIT CLEAN-CHECKOUT VERIFICATION PASS (2026-12-28).** The portable release package was re-cut from the qualified release pair and the F1-R6 §10 packaged procedure (self-test, packaged release acceptance, packaged watchdog negatives, read-only evidence monitor, real-data backup/restore) passed **on the build host itself**, against the code state that includes Stage F2/F3 durable persistence. The exact-commit clean-checkout verification then passed at `04f69d2` after three fresh-clone gap fixes recorded in §5.

## 1. Package provenance

- Built and packaged on the build host from branch `f1-qualification-scripts`.
- The release pair was produced by the `verify.ps1` `tauri build --no-bundle` stage of the 2026-12-28 13:27&ndash;13:56 run (**exit 0**, [SESSION_HANDOFF.md](SESSION_HANDOFF.md) environment record). The last code-bearing commit at build time was `36d0131`; `d1903aa`, `d990e0c` and `565221d` are documentation-only. `build.rs` built and staged the paired release watchdog beside the studio and embedded its SHA-256.
- Packaged at HEAD `565221de7cbc0e5687aaeef9aa252db3109f1f7c` from a clean tree by `scripts/package-portable.ps1` (package-only). All package-internal verification passed: staged copies match sources, archive inventory is exactly the two executables, extracted copies match sources, and the studio image embeds the paired watchdog SHA-256. The pre-F1R7 package (`43356E85…`, F1R6-era) was moved to `target/release/distributable/superseded-20261228-182219/`.

| Artifact | SHA-256 | Bytes |
| --- | --- | --- |
| `MacroVix-Studio-0.1.0-win64.zip` | `CFF475E8A309832BCA32816BAC7A8F86D6AC663861C041C233B88051E14403DF` | 11,026,001 |
| `macrovix-studio.exe` | `B84DB4C32CFCE9A0C630C98A23C6D74617773C67F019BB00B74D0B20337EAA71` | 22,140,928 |
| `macrovix-job-watchdog.exe` | `E0184FF3953031A3965B51C9BE5181BE0C30AF9937CB44D1E1329227992D61E5` | 3,239,424 |

Manifest (git-ignored output): `target/release/distributable/MacroVix-Studio-0.1.0-win64.manifest.json` records git head `565221d…`, branch `f1-qualification-scripts`, `dirty: false`, toolchains Rust 1.100.1 / .NET SDK 10.0.404, and all four verification flags true.

## 2. Host E2E procedure

The F1R6 §10 procedure, executed as one script with guaranteed backup/restore, 18:29:23&ndash;18:30:35 local (72 s wall clock):

1. Fresh extraction into `%TEMP%\MacroVix-F1R7-Package-20261228-182923`; archive, studio and watchdog SHA-256s, the studio-embeds-watchdog-pin check, and the exactly-two-files inventory check all passed before anything ran.
2. Full recursive backup of the real `%LOCALAPPDATA%\com.macrovix.studio` (156 files, 4.2 MB) to `%TEMP%\MacroVix-Studio-data-backup-20261228-182928`.
3. Read-only evidence monitor (`tools/release-qualification/monitor.mjs`) on the real data directory's `studio.sqlite3`.
4. With `MACROVIX_STUDIO_EXE` = the extracted release executable and `MACROVIX_APP_DATA_DIR` = the real data directory: `stage-f1-recovery-acceptance.self-test.mjs`, then `release-acceptance.mjs`, then `negative-watchdog.mjs` (all against the extracted package).
5. Monitor stopped via its stop file; the real data directory was deleted and fully restored from the backup (`DATA RESTORED` at 18:30:35). The backup itself was preserved intact (156 files).

## 3. Results

| Check | Result |
| --- | --- |
| Archive / studio / watchdog SHA-256 + pin + inventory | match (the run aborts otherwise) |
| `stage-f1-recovery-acceptance.self-test.mjs` | `PASS stage-f1-recovery-acceptance self-test (8/8).` (the failure blocks it prints are its deliberate failures) |
| `release-acceptance.mjs` | `PASS packaged release acceptance (37 checks).` (18:29:32&ndash;18:30:13) |
| `negative-watchdog.mjs` | `PASS packaged watchdog negative qualification (17 checks).` (18:30:13&ndash;18:30:28); its final check confirmed the extracted package watchdog remained byte-identical after the run |
| Studio images observed | 7 sampled, **all** SHA-256 `B84DB4C3…`: 5 from the extracted install directory, 2 byte-identical copies in the negative test's disposable `%TEMP%\macrovix-negative-*` directories |
| Watchdog images observed | 8 sampled; 6 fingerprinted, **all** SHA-256 `E0184FF3…` and **all** from the extracted install directory; 2 records with null path/hash (crash-test processes that exited before the read-only monitor could fingerprint them — see §4) |

**Durable rows** (monitor record, `monitor_summary.json`):

- Crash run `q_crash`: `unknown` ("C# build was running when application terminated"), compile quiescence from `watchdog_job_object` with 0 active processes, resolved on `job_object_quiescence_witness` (`windows_job_object_watchdog`); the following fresh build `q_fresh` `completed`.
- Mutation-guard run `q_mut`: `failed` ("C# source file modified after build preview."), no recovery required.
- Synthetic-failure run `q_bad`: `failed` ("dotnet build exited with code 1."), no recovery required.
- Baseline run `q_b1`: `completed`; restore+compile quiescence from `live_job_object` with 0 active processes.
- Missing watchdog `n_missing`: `failed` ("Failed to configure Job Object watchdog for asset preparation."), no recovery required.
- Tampered watchdog `n_tampered`: `unknown` ("Failed to spawn contained dotnet restore worker"), resolved on `pre_spawn_no_worker_dispatched` (`windows_job_object_kill_on_close`).

## 4. Differences from F1R6 §12

- **Same host as the build.** F1R6 §12 ran on `RL1`, a separate machine; this run closes the packaged-release host E2E on the machine that produced the package, using the same documented procedure and scripts (`tools/release-qualification/`, unchanged).
- **Real Studio data directory existed** (on `RL1` it did not): full backup before, delete + full restore after; the backup is preserved for the operator.
- **Console output saved**: the complete transcript is `C:\Users\ketan\AppData\Local\Temp\opencode\macrovix-tools-dl\f1r7-packaged-e2e.log` (SHA-256 `25F216B9A1F9511305B8E4694E4CCAB2BAA1BE90BBC77EEB974A9C0A32A37615`); the monitor record is `%TEMP%\MacroVix-F1R7-monitor-20261228-182930\monitor_summary.json` (SHA-256 `224C45EAC7341565902C0ADF45C0661EAB1EDB154CA30B4D05016B78B33CFFD4`). Both are git-ignored, local only (F1R6 noted its console output was not saved).
- **2 of 8 sampled watchdog records have null path/SHA-256** (pids 5128, 24756; created 18:29:45 / 18:30:00 local, inside the `release-acceptance` crash/restart window): deliberately crashed processes that exited before the read-only monitor could fingerprint them. No fingerprinted watchdog image deviated from the packaged hash or the extracted directory. The tampered negative's companion was not sampled at all (sub-second lifetime); its fail-closed behavior is asserted by the 17 negative checks, the `n_tampered` durable row, and the negative script's extracted-package-unchanged check.
- The durable-row narrative matches F1R6 §12 (crash `unknown` &rarr; quiescence &rarr; resolved &rarr; fresh `completed`; missing `failed`; tampered `unknown` &rarr; `pre_spawn_no_worker_dispatched`), now on a build that additionally contains the F2/F3 durable persistence schemas (`0014`, `0015`).

## 5. Exact-commit clean-checkout verification (PASS)

`scripts/clean-checkout-verify.ps1 -Commit 04f69d234e18ff7152c69c34339e469b523a29de` on 2026-12-28 (evening), after pushing `f1-qualification-scripts` to `origin` with explicit operator authorization (three push authorizations: the F1-R7 checkpoint, the harness fixes, the profile fix). Result: fresh GitHub clone of the exact commit, `doctor.ps1` PASS, full pipeline **exit 0**, tree clean:

```
PASS clean-checkout verification: commit 04f69d234e18ff7152c69c34339e469b523a29de, doctor + full pipeline exit 0, tree clean.
```

All stages green in the fresh clone: doctor, frontend lint/typecheck/tests (protocol 17, studio 45/45), contract fixtures, .NET build/tests, `tauri build --no-bundle`, the three desktop smokes, `cargo fmt/clippy`, the full workspace test suite, and the IPC ignored stage (**10/10** &mdash; the first fresh-clone execution of that stage, which launches the .NET mock bridge built earlier in the same verify run). The studio bin suite passed because of the `5783fa4` EOL pin, and the `git::mutation` staging tests passed because of the `04f69d2` profile fix.

Three fresh-clone gaps were found and fixed on the way to this pass, each committed and pushed with explicit operator authorization:

| Commit | Gap found in the clone | Fix | Local validation |
| --- | --- | --- | --- |
| `3af9923` | `external_worker_tests` 2/6 failed: the `MacroVix.SyntheticWorker` fixture DLL is git-ignored output that `verify.ps1` never built in a fresh clone (the main tree had it from 2026-12-02). | `verify.ps1` builds the fixture csproj (deterministic, dependency-free, outside the product solution) after the solution build. | fixture build exit 0; the tests passed in the next clone. |
| `5783fa4` | Studio bin suite failed `authoritative_preview_enforces_identity_expiry_and_execute_runtime_scope` with "Artifact SHA-256 mismatch": `tools/workers/synthetic-node-worker.mjs` is pinned by `EXPECTED_NODE_WORKER_SHA256` but had no `.gitattributes` coverage, so a fresh clone on an `autocrlf=true` machine checks it out CRLF and breaks the pin (index blob `03CADCEE…`; CRLF checkout `824D688E…`). | Targeted `text eol=lf` rule for the pinned file, matching the repo's existing pinned-fixture convention. | Simulation clone: CRLF `824D688E…` &rarr; LF `03CADCEE…` with the rule; studio bin suite then passed 57/57 in the clone. |
| `04f69d2` | Workbench lib suite failed `active_pinned_git_stage_interruption…` / `…timeout_terminates_child…` ("active-Git worker did not launch its pinned Git child"). Not a fresh-clone gap: the tests fail on the build host too when the worker exceeds the 90 s readiness window. The worker hashes the 16 &times; 8 MiB selected set 3&ndash;4 times with the hand-rolled SHA-256 (`sha256_hex_bytes`, workbench `sha256_hex`) which runs at ~8 MB/s in the debug profile, costing 58&ndash;66 s before the pinned `git add` spawns; any parallel load exceeded the window. The 2026-12-28 13:56 pass was margin. | `[profile.dev] opt-level = 1` in the workspace `Cargo.toml` (member-scoped overrides are silently ignored by Cargo, so the global dev profile is the lever). Overflow checks and debug assertions remain on; release builds are unaffected, so the packaged pair provenance (§1) stands. | Instrumented worker timeline: ready at 65.6 s &rarr; **5.3 s**; pair run 122.6 s FAIL &rarr; **9.83 s PASS (2/2)**; full workbench lib suite 139.4 s (2 failed) &rarr; **48.15 s (155/0/1)**. |

Commits after the verified `04f69d2` through `65bd040` (this sign-off record) are documentation-only. Later commits begin separately recorded Phase 5 work: F2-R1 (ADR-048) adds the `debug_external_resolve_recovery` recovery command for the still-disabled Stage F2 and does not alter the F1 build/dispatch path or the qualified package; the package provenance (§1) remains the F1-qualified pair.

## 6. Remaining for F1 sign-off

- Operator formal sign-off of Stage F1 (all machine-verifiable F1 gates now pass: `verify.ps1` exit 0, packaged host E2E PASS, exact-commit clean-checkout PASS).
- F2/F3 production dispatch gates remain disabled (`NETCOREDBG_DEBUGGER_ENABLED`, `DEBUGPY_DEBUGGER_ENABLED`, `EXTERNAL_BATCH_ENABLED`, `EXTERNAL_DEBUGGER_ENABLED` all `false`); native gates `NQ-03b`, `NQ-07`, `NQ-08` remain open; ADR-044 remains proposed/unapproved.
