# Stage F1 verification — 2026-12-13

Phase 5 remains **IN PROGRESS — NOT COMPLETE**. This record concerns controlled C# workspace builds only. F2/F3 remain disabled, the main-window ACL remains 45 entries, and ADR-044 remains proposed/unapproved. No CorelDRAW activation, COM/VBA/GMS operation, commit, or push is authorized by this verification.

## Revision and environment

Base revision: `afb41ee807a8fb4024e6cfee50bf812eb2386f0b` on `main`, with 16 pre-existing modified files at the start. All evidence in this record applies to the dirty working tree, not to the base commit alone. No exact-final-commit clean-checkout claim is made.

Verified installed tools: PowerShell 7.7.0, Node 26.13.1, pnpm 12.23.0, .NET SDK 10.0.404, rustc/cargo 1.100.1, Build Tools 17.14.37906.3, Windows SDK 10.0.26100.0, WebView2 158.0.4370.61. `scripts/doctor.ps1` passes.

For this session only, PATH was shortened to installed Windows, Node/npm, Rust, .NET, Git and PowerShell directories. Initial C# tests failed with access-denied errors under the sandbox's default temp directory. Final verification uses `TEMP` and `TMP` pointing to the repository's ignored `smoke-artifacts/f1-temp` directory. No system environment or supply-chain policy was changed. A trial outside the repository at `D:/workspace` was denied and abandoned.

## Corrections in this verification slice

- Reject control characters, MSBuild property/escape expansion characters, and wildcards in source paths; add denial regressions.
- Disable ancestor `Directory.Build.props`, `Directory.Build.targets`, and `Directory.Packages.props` imports on both restore and build command lines. Pin SDK selection with a read-locked generated `global.json`. A regression builds successfully with deliberately invalid build configuration and SDK selection in the staging ancestor.
- Add a hard-linked source denial regression. Windows denies creation of its actual NTFS fixture (`Access is denied`, error 5). It remains a failing qualification test, separated from the lifecycle test so that the other service checks still run; it is not skipped or replaced with a mock.
- Add command-path coverage for expired previews and the public minimum 1,000 ms deadline using a real compiler workload. Check durable `unknown`/recovery state and refusal of previously issued previews and replay after timeout.
- Replace cancellation's fixed 80 ms guess with synchronization on actual asset preparation; require cancellation after worker dispatch. The original timing-based cancellation test failed during this review and was corrected without weakening its containment requirements.
- Propagate failure-outcome persistence errors. Abort application startup if interrupted-run reconciliation fails rather than silently continuing.
- Preserve `unknown` lifecycle when cancellation lacks a proven quiescence witness; do not claim Job Object termination without evidence.
- Correct stale Phase 5 planning/33-ACL statements in the roadmap and checklist, and the F1 desktop script's stale 42-ACL comment.

## Verification commands and results

| Command | Result |
| --- | --- |
| `pwsh -NoProfile -File scripts/doctor.ps1` | PASS |
| `pwsh -NoProfile -File tests/contract/Test-Phase01Contracts.ps1` | PASS |
| `pwsh -NoProfile -File tests/contract/Test-Phase05Contracts.ps1` | PASS |
| `pnpm lint` | PASS, all six codegen checks |
| `pnpm typecheck` | PASS |
| `pnpm test` | PASS, protocol 17/17 and Studio 45/45 |
| `pnpm --filter @macrovix/studio build` | PASS; existing large-chunk warning |
| `dotnet build native/MacroVix.sln --no-restore -warnaserror -m:1 --disable-build-servers -v:minimal` | PASS, zero warnings/errors |
| `dotnet run --project native/tests/MacroVix.Protocol.Tests --no-build --disable-build-servers` | PASS |
| `cargo test --locked -p macrovix-execution-manager --test csharp_build_feasibility_tests -- --nocapture` | Final expanded suite: 2 PASS / 1 FAIL. Lifecycle and synthetic feasibility pass; hard-link fixture creation fails with Windows error 5. Zero skipped tests. |
| `cargo test --locked --workspace` | FAIL at the hard-link fixture setup (before splitting it into a separate test); all 17 database tests and artwork-target validation passed before this failure. Later workspace suites were not reached. This is a pre-final-cancellation-correction checkpoint, not a final full-workspace pass. |
| `cargo test --locked -p macrovix-execution-manager --test execution_tests -- --nocapture` | 6 PASS / 1 FAIL: unchanged `synthetic_job_object_containment_and_descendant_quiescence` fails `killed.timed_out` because its ping workload exits immediately in this environment. Zero skipped tests; no native containment claim is made from the six mock/model passes. |
| `cargo test --locked -p macrovix-studio build_commands::tests -- --nocapture` | Final run PASS 3/3: fresh build/auth/replay, cancellation/seeded restart, deadline/expired-preview tests. 38 unrelated unit tests and 1 integration test filtered, not counted as passes. |
| `cargo test --locked -p macrovix-execution-manager --test runtime_consent_tests --test external_batch_tests` | PASS 4/4 consent tests and 1/1 batch model test; batch production dispatch remains disabled. |
| `cargo fmt --all --check` | PASS |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | Final incremental run PASS |
| `cargo build --locked -p macrovix-studio` | PASS, rebuilt debug binary with current frontend distribution |
| `cargo build --locked -p macrovix-workbench --example issue_local_grant` | PASS, rebuilt helper used only with disposable test state |
| `pwsh -NoProfile -File scripts/desktop-smoke.ps1 -Executable D:/ketan/github/macrovix/target/debug/macrovix-studio.exe -EvidenceDirectory D:/ketan/github/macrovix/smoke-artifacts` | Final debug binary PASS: window startup, 976x689 screenshot, clean exit code 0. Disposable state and WebView profile; this is not release-binary or complete interactive acceptance qualification. |
| `node --check apps/studio/e2e/stage-f1-csharp-build-acceptance.mjs` | PASS |
| `node apps/studio/e2e/stage-f1-csharp-build-acceptance.mjs` | BLOCKED before assertions at WebView2 CDP connection. The runner cannot connect to loopback; an independent Node HTTP server/client probe returns `connect EACCES 127.0.0.1:<ephemeral-port>`. No test-side restore assets were prepared. No acceptance pass is claimed. |
| `pwsh -NoProfile -File scripts/verify.ps1` | BLOCKED at `pnpm install --frozen-lockfile --ignore-scripts`, stalled at supply-chain verification 0/92 entries; interrupted. No policy bypass. Later script stages were not reached. |

Final rebuilt debug artifact: `target/debug/macrovix-studio.exe`, 27,455,488 bytes, SHA-256 `213CE6D091BEB027D8E87BD4F4791C0EB8D1EDE047BAAFA2A8CE31E8E5B7A6E5`. Final smoke screenshot: ignored `smoke-artifacts/desktop-smoke-20261213-154816.png`. A prior smoke run passed on an earlier binary before the conservative cancellation correction and is not used as final-binary evidence. No final release binary was qualified.

`C:/Windows/System32/PING.EXE -n 1 127.0.0.1` returns `Unable to contact IP driver. General failure.` and exit code 1 in this sandbox. The existing ping-based descendant-containment regression remains unchanged; a failure of its timeout assertion must not be reported as a containment qualification pass.

## Qualification limits

The restart command-path test seeds an interrupted build row and invokes the real startup reconciliation routine. It does not terminate and restart an operating-system process while a build is running. The test-only recovery exercise calls `resolve_build_recovery`; this is not proof of a production operator recovery flow or verified quiescence evidence. The Build UI has no qualified operator recovery clearance command. These remain explicit sign-off gaps even when service and command-path tests pass.

`scripts/verify.ps1` is not a substitute for the F1 script: it does not invoke the F1 acceptance script. Full native qualification and exact-final-commit verification remain outside this dirty-tree evidence.

## Files and decision

This review changed `crates/execution-manager/src/{runtime_consent,csharp_build}.rs`, `crates/execution-manager/tests/csharp_build_feasibility_tests.rs`, `apps/studio/src-tauri/src/{build_commands,main}.rs`, and `apps/studio/e2e/stage-f1-csharp-build-acceptance.mjs`. Documentation changes are in README, the Phase 5 completion matrix/checklist, ROADMAP, the Stage F implementation proposal and this new record. The execution fixture's extra trailing blank line was removed. Pre-existing schema, database, external-gate and test edits remain preserved. Dependencies, migrations, the ACL and ADR-044 were not changed by this review.

**F1 decision: enabled, hardened, but NOT SIGNED OFF.** Obtain real hard-link denial and unchanged descendant-containment evidence on a host that supports those fixtures, run the updated desktop acceptance with functioning loopback/CDP, qualify an actual in-flight crash/restart, and deliver a verified operator recovery-clearance flow before final F1 sign-off. The full verification script and final accepted-commit clean-checkout gates also remain open. The next vertical slice remains F1 recovery and final host qualification; do not activate F2/F3 or close Phase 5.
