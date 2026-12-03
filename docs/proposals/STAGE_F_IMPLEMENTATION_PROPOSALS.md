# Stage F Implementation Proposals (Design & Inactive Gate Specification)

**Status:** Proposal Only — Inactive until Stage F authorization  
**ACL Status:** No production capability changes in Stage E (`capabilities/main.json` remains 39 entries)  
**Database Status:** No migration `0010` created in Stage E

---

## 1. Controlled C# Workspace Build Proposal

- **Feature Gate:** `CSHARP_WORKSPACE_BUILD_ENABLED = false` (`crates/execution-manager/src/runtime_consent.rs`)
- **Authorization Scope:** Proposed `Scope::BuildWorkspace` (explicit, time-bounded, workspace-bound, separate from `Scope::ExecuteRuntime`)
- **Backend-Generated Project Model:**
  - `generate_restricted_sdk_csproj(assembly_name, cs_rel_paths)` generates a minimal `<Project Sdk="Microsoft.NET.Sdk">` with `<EnableDefaultCompileItems>false</EnableDefaultCompileItems>` and `<RestorePackagesWithLockFile>false</RestorePackagesWithLockFile>`.
  - `validate_restricted_sdk_csproj_text(project_dir, csproj_text)` rejects `Directory.Build.props`, `Directory.Build.targets`, `NuGet.Config`, `<Import>`, `<UsingTask>`, `<Analyzer>`, `<PackageReference>`, `<ProjectReference>`, `<Exec>`, `<PreBuildEvent>`, `<PostBuildEvent>`, `<MSBuild>`, `<AdditionalProbingPaths>`.
  - Build command invokes verified `dotnet.exe` (`5AFEE2B69A204504B1E4CEE3ABDBE5572726CC063F0AC74FD7DC1A5E32BC68D1`) with `--no-restore`, `DOTNET_SKIP_FIRST_TIME_EXPERIENCE=1`, `DOTNET_CLI_TELEMETRY_OPTOUT=1`, Job Object containment, and post-build staging of the produced `.dll`, `.runtimeconfig.json`, and `.deps.json` before any `ExecuteRuntime` preview.
- **Proposed Typed Tauri Commands (Inactive):**
  - `build_workspace_preview`
  - `build_workspace_run`
- **Proposed ACL Addition (Requires Stage F Approval):**
  - `allow-build-workspace-preview`, `allow-build-workspace-run` in `capabilities/main.json` (not added in Stage E).

---

## 2. External Debugger Proposal (`debugpy` & `netcoredbg`)

- **Feature Gate:** `EXTERNAL_DEBUGGER_ENABLED = false` (`crates/execution-manager/src/runtime_consent.rs`)
- **Authorization Scope:** Proposed `Scope::DebugExternal` (separate from `Scope::ExecuteRuntime` and `Scope::BuildWorkspace`)
- **Tooling Provenance & Disclosures:**
  - `debugpy 1.8.22` in `%LOCALAPPDATA%\MacroVix\tools\debugpy-venv\Scripts\python.exe` (`21BBA1950703B0E1EBCC93909BDDF26FF168BB50241A1D511C4C427850C7C005`) over stdio DAP (`-m debugpy.adapter`), loopback-only internal attach, session-ownership checks on every `frameId`/`variablesReference`, Job Object termination on disconnect/timeout.
  - `netcoredbg 3.2.0-1092` in `%LOCALAPPDATA%\MacroVix\tools\netcoredbg-3.2.0-1092\netcoredbg\netcoredbg.exe` (`23FC802837918718C779A2C6F2772D6119D74B7D1DB0FB254FDCD6DE64215E8F`) — **Explicit Security Disclosure:** `NotSigned` (unsigned binary; verified by pinned SHA-256 + `FILE_SHARE_READ` lock + Job Object containment; requires explicit operator acceptance in Stage F before production enablement).
- **Proposed Typed Tauri Commands (Inactive):**
  - `debug_external_start`
  - `debug_external_command` (stepIn, next, stepOut, continue, stackTrace, scopes, variables, terminate)
- **Proposed ACL Addition (Requires Stage F Approval):**
  - `allow-debug-external-start`, `allow-debug-external-command` in `capabilities/main.json` (not added in Stage E).

---

## 3. External Batch Execution Plan

- **Scope & Persistence:** Reuse `batch_runs` / `batch_items` with explicit per-item authoritative preview IDs and single-use `runtime_consents` rows; no wildcard or multi-item implicit consent.
- **Collision & Failure Policy:** Support `fail`, `skip`, and `stop` policies; isolate each item in its own per-execution staging directory and Job Object; halt batch immediately on `UNKNOWN` / `recoveryRequired = true` or cancelled state.
- **Containment & Concurrency:** Strict sequential or bounded-worker pool (`max_concurrent <= 2`), zero CorelDRAW COM contact, zero Node `--inspect`.
