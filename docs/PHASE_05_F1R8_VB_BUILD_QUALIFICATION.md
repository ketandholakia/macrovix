# Phase 5 — Stage F1-R8: VB.NET Controlled Workspace Build Qualification

Status: **PASSED — implemented and live-qualified in the coding-agent environment (2026-12-29).** Scope: the Stage F1 controlled workspace build path extended from C#-only to C#/VB.NET per [ADR-051](adr/ADR-051.md). This is machine-gate evidence only; formal Stage F1 sign-off remains with the operator.

## 1. Scope and motivation
The authoritative Phase 5 scope (`Python/VB.NET/JS, DAP, batch, verified GMS`) left exactly one runtime-language gap in the delivered state: the Stage F1 controlled build path refused non-`.cs` sources ([PHASE_05_REMAINDER_ASSESSMENT.md](PHASE_05_REMAINDER_ASSESSMENT.md) item A1). Execution of built assemblies was already language-agnostic (Stage D prebuilt path). The slice therefore touches only the build validation/generation/staging layer.

### Decisive experiment (compiler selection is extension-based)
Replicated the F1 invocation style with the pinned `dotnet 10.0.404` on 2026-12-29, disposable temp project, cleared `NuGet.Config`, `--ignore-failed-sources`, then `--no-restore` build:

| Case | Result |
|---|---|
| `.csproj` + `<Compile Include="src/Program.vb" />` | Build **FAILED** — C# compiler parses the VB source: `Program.vb(1,15): error CS1003`, `Program.vb(5,11): error CS1002` |
| Identical template staged as `.vbproj` + the same `.vb` item | Build **succeeded** (0 warnings, 0 errors, 2.36 s), producing `App.dll`, `App.exe`, `App.runtimeconfig.json`, `App.deps.json` — the same trio the F1 manifest verification checks; C#-only `<ImplicitUsings>`/`<Nullable>` properties harmlessly ignored by Vbc |

This fixed the design: one shared SDK template, project file extension per language, no new properties, no per-language restore differences.

## 2. Changed surface (commits `6305afe`, `86c7df5`)
- `crates/execution-manager/src/runtime_consent.rs`: path-safety gauntlet extracted to `normalize_source_rel_path`; new `normalize_vb_rel_path`; new `BuildLanguage` (`from_source_rel_paths`, `project_file_ext`, `normalize_rel`); `generate_restricted_sdk_csproj` → `generate_restricted_sdk_project(assembly, paths, language)` with per-language messages; family gate doc updated.
- `crates/execution-manager/src/csharp_build.rs`: `CSharpBuildPreview.language`; `prepare_preview` partitions and stores the language before normalization; staged and MSBuild project files use `{assembly}.csproj`/`{assembly}.vbproj`; staged-project hash messages generalized; module doc updated.
- `crates/execution-manager/tests/csharp_build_feasibility_tests.rs`: new `stage_f_vb_build_service_language_partition_and_live_vbproj_build` (partition + mixed/unrecognized refusals + VB path gauntlet + live contained `.vbproj` build with 60 s budget + no-auto-exec sentinel + staged `.vbproj`/DLL assertions + BC-coded diagnostics on an invalid VB source).
- `apps/studio/e2e/stage-f1-vb-build-acceptance.mjs` (new, 20 checks).

Deliberately unchanged: DB schema (no migration), ACL (still exactly 50), `BuildWorkspacePreviewOutput` field names, frontend, contracts, and every other command path.

## 3. Live acceptance
Harness: [stage-f1-vb-build-acceptance.mjs](../apps/studio/e2e/stage-f1-vb-build-acceptance.mjs) (exact committed file `86c7df5`), run 1, 2026-12-29, log `%TEMP%\opencode\f1r8-vb-run1.log` — **20/20 PASS, exit 0**, real Studio window over CDP:

1. Disposable project created; VB sources written (`Program.vb` with an execution sentinel + `Util.vb` helper; `Bad.vb` for diagnostics).
2. Missing `build_workspace` grant refused (execute_runtime cannot authorize builds).
3. Grant issued → preview binds both `.vb` sources; **multi-file VB.NET build completes** with a verified manifest trio (each of `dll`/`runtimeconfig`/`deps` re-hashed on disk against the manifest).
4. Execution sentinel absent — the build never auto-executes the compiled assembly.
5. `build_runs` persisted `lifecycle=completed`, `recovery_required=0`; exactly one consumed consent; staging dir is unpredictable (`csb_stg_*`, build-id-free).
6. The staged project file is `StageF1VbApp.vbproj` binding the `.vb` sources (read from `%TEMP%\macrovix-stagef1-build\<staging_dir>`).
7. Mixed `.vb`+`.cs` set refused; `../escape.vb` traversal refused; source substitution after preview refused; consumed-preview replay refused.
8. `Bad.vb` build fails cleanly with **BC-coded error diagnostics** (VB compiler surfaced through the same bounded diagnostics parser).
9. Studio Build tab renders; `capabilities/main.json` ACL is exactly **50**.

### No-regression evidence
- `stage-f1-csharp-build-acceptance.mjs` re-run post-change: **21/21 PASS, exit 0** (log `%TEMP%\opencode\f1r8-csharp-rerun2.log`).
- `csharp_build_feasibility_tests` 4/4 (existing C# tests unchanged and passing).
- `macrovix-studio` bin suite **61/61**; `runtime_consent_tests` **4/4**.

### Verification ledger
- `cargo fmt --all --check` — clean.
- `cargo clippy -p macrovix-execution-manager --all-targets` — clean; `cargo clippy -p macrovix-studio --all-targets -- -D warnings` — clean.

## 4. Environmental issues (documented, not changed here)
1. **Transient restore-spawn failures under post-suite load (new observation this slice).** Two `Failed to spawn contained dotnet restore worker.` errors occurred while re-running the F1 C# harness immediately after the heavy studio-suite + harness window; identical steps succeeded once the machine was quiet (probe run completed with a full verified manifest; harness re-run 21/21). The watchdog readiness handshake allows only 5 s for the watchdog's readiness ack (`external_worker.rs`, `recv_timeout(Duration::from_secs(5))`), the same load-sensitivity class as the tight MSBuild budgets below. ADR-051 decision 6 records this; a handshake-budget change, if approved, is a separate change with its own evidence.
2. **Pre-existing load-sensitive MSBuild budget** (`stage_f_csharp_build_service_lifecycle_denials_and_diagnostics`, 1.5 s cold budgets) times out under suite load and passes in isolation — unchanged since `db393af`, documented in [PHASE_05_F3R1_BATCH_QUALIFICATION.md](PHASE_05_F3R1_BATCH_QUALIFICATION.md) §4; quiet-box re-run or budget recalibration remains a separate approved change.
3. **Pre-existing synthetic-dotnet worker pin drift** (`EXPECTED_DOTNET_WORKER_SHA256` vs the DLL rebuilt by `verify.ps1` on 2026-12-29 morning) — fail-closed by design; unrelated to this slice (this harness's VB path never stages the synthetic worker; dotnet is the real pinned SDK).

## 5. Limitations and posture
- Execution of the produced VB assembly reuses the qualified Stage D prebuilt path; this harness does not re-run it (language-agnostic by construction).
- All production dispatch gates remain `false` at HEAD (`NETCOREDBG_DEBUGGER_ENABLED`, `DEBUGPY_DEBUGGER_ENABLED`, `EXTERNAL_BATCH_ENABLED`, `EXTERNAL_DEBUGGER_ENABLED`); the workspace-build family gate (`CSHARP_WORKSPACE_BUILD_ENABLED = true`) now covers both languages and remains **NOT SIGNED OFF** pending operator review.
- ACL remains exactly 50 ([ADR-050](adr/ADR-050.md)); no permission added or removed.
- Native gates `NQ-03b`, `NQ-07`, `NQ-08` remain open; [ADR-044](adr/ADR-044.md) was accepted 2026-12-29 (same day, after this record was written; Option B).
