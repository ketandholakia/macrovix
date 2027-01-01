# Stage F1-R verification — 2026-12-13

Phase 5 remains **IN PROGRESS — NOT COMPLETE**. F1-R3 recovery architecture, migration `0012_build_recovery_resolutions.sql`, 47-entry ACL ([ADR-045](adr/ADR-045.md)), F1-R2B deterministic containment helper, and F1-R4 actual in-flight OS crash/restart qualification are implemented and verified in the dirty working tree. F1 remains **NOT SIGNED OFF** pending host-side NTFS hard-link fixture execution and interactive Windows desktop (`stage-f1-csharp-build-acceptance.mjs` + `scripts/verify.ps1`) qualification. F2/F3 remain disabled and ADR-044 remains proposed/unapproved.

## Revision and artifact

- Base revision: `afb41ee807a8fb4024e6cfee50bf812eb2386f0b` on `main` (dirty working tree; no commit/push).
- Rebuilt debug artifact: `target/debug/macrovix-studio.exe`, `27,691,008` bytes, SHA-256 `4F98EC7D05A78B3A1817BB90C7CE696A63DFF29402EF9C88DCF40AE37C8FC320`.

## Implemented F1-R3 & F1-R2B changes

- **Recovery Architecture ([ADR-045](adr/ADR-045.md))**: Replaced evidence-free `resolve_build_recovery` with `VerifiedBuildRecoveryEvidence` (private construction boundary, backend-computed canonical SHA-256 digest) and atomic `record_build_recovery_resolution` preserving historical `unknown`/`cancelled` build outcomes.
- **Process Witness Persistence**: `ContainedWorker::spawn_verified_with_witness_hook` uses `CREATE_SUSPENDED` + `ResumeThread` so `DbBuildProcessObserver` persists `(build_id, step, root_pid, creation_time_100ns)` into `build_process_witnesses` before `dotnet.exe` executes. Post-crash verification uses `verify_process_identity_exited` (`OpenProcess` + `GetProcessTimes` + `GetExitCodeProcess`, immune to PID reuse).
- **Migration `0012_build_recovery_resolutions.sql`**: Adds `build_runs.staging_dir_name`, `build_process_witnesses`, and append-only `build_recovery_resolutions` (with `UPDATE`/`DELETE` abort triggers).
- **IPC & 47-Entry ACL**: Added `build_workspace_status` and `build_workspace_resolve_recovery` (`capabilities/main.json` 45 → 47, `permissions/build-workspace.toml`, `build.rs`, `main.rs`).
- **Build UI ([ExecutionPanel.tsx](../apps/studio/src/execution/ExecutionPanel.tsx))**: Added 7-state recovery workflow (`none`, `required`, `verifying`, `insufficient_evidence`, `verification_failed`, `persistence_failed`, `resolved`), `Verify and Resolve Recovery` action, and build control disabling while recovery is blocked.
- **Deterministic Containment Helper**: Added test-only `containment_probe_helper` (zero network/ICMP) for `synthetic_job_object_containment_and_descendant_quiescence`.

## Verification commands and results

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | **PASS** |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | **PASS** |
| `cargo test --locked -p macrovix-database` | **PASS** (18/18, including `migration_0012_tests` 1/1) |
| `cargo test --locked -p macrovix-execution-manager --test execution_tests -- --nocapture` | **PASS** (7/7, including `synthetic_job_object_containment_and_descendant_quiescence` with `containment_probe_helper`) |
| `cargo test --locked -p macrovix-studio security_tests` | **PASS** (12/12, including 47-entry ACL allowlist) |
| `cargo test --locked -p macrovix-studio build_commands::tests` | **PASS** (5/5, including `f1_r3_status_auth_cross_workspace_and_recovery_denials` and `f1_r4_actual_inflight_os_crash_restart_recovery_and_fresh_rebuild`) |
| `cargo test --locked -p macrovix-execution-manager --test csharp_build_feasibility_tests -- --nocapture` | **2 PASS / 1 FAIL** (`stage_f_hard_linked_source_is_refused` blocked by sandbox Win32 error 5 `Access is denied` on hard-link fixture creation) |
| `pnpm lint` / `pnpm typecheck` / `pnpm test` / `pnpm --filter @macrovix/studio build` | **PASS** (6/6 codegen checks, TS typecheck, 17/17 protocol + 45/45 Studio tests, Vite build) |
| `dotnet build native/MacroVix.sln --no-restore -warnaserror -m:1 --disable-build-servers -v:minimal` & `MacroVix.Protocol.Tests` | **PASS** (0 warnings/errors) |
| `node --check apps/studio/e2e/stage-f1-csharp-build-acceptance.mjs` | **PASS** |
| `node apps/studio/e2e/stage-f1-csharp-build-acceptance.mjs` / `scripts/doctor.ps1` / `scripts/verify.ps1` | **BLOCKED in sandbox** (`WindowsApps\pwsh.exe` access denied, loopback `EACCES 127.0.0.1`, offline supply-chain check) |

## Host qualification handoff (unrestricted Windows desktop)

Run the following in an interactive Windows PowerShell 7.5+ host session at `D:\ketan\github\macrovix`:

```powershell
pwsh -NoProfile -File scripts/doctor.ps1
cargo test --locked -p macrovix-execution-manager --test csharp_build_feasibility_tests -- --nocapture
pwsh -NoProfile -File scripts/desktop-smoke.ps1 -Executable D:/ketan/github/macrovix/target/debug/macrovix-studio.exe -EvidenceDirectory D:/ketan/github/macrovix/smoke-artifacts
node apps/studio/e2e/stage-f1-csharp-build-acceptance.mjs
pwsh -NoProfile -File scripts/verify.ps1
```
