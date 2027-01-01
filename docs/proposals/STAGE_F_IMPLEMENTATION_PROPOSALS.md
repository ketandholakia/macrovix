# Stage F Implementation Proposals (Design & Inactive Gate Specification)

**Status:** Historical proposal; implementation has advanced, but this document is not authorization or qualification evidence. Original Phase 5 remains IN PROGRESS and ADR-044 remains proposed/unapproved.

**Current ACL:** Exactly 47 main-window permissions ([ADR-045](../adr/ADR-045.md)). ACL membership does not enable a dispatch path.

**Current production gates:** F1 C# build dispatch is enabled but qualification incomplete; F2 netcoredbg and F3 external batch dispatch are explicitly disabled pending production-path hardening and qualification. debugpy, Node inspector, and native debugging remain disabled.

---

## 1. Controlled C# Workspace Build Proposal

- **Current Feature Gate:** `CSHARP_WORKSPACE_BUILD_ENABLED = true`; final command-path tests pass 3/3, lifecycle/feasibility tests pass 2/2, and a separate hard-link denial test fails at OS fixture creation. Rebuilt debug window smoke passes; updated real-window acceptance is blocked by loopback/CDP `EACCES`. Actual in-flight restart and a qualified operator recovery-clearance flow remain open; see [F1 verification](../PHASE_05_F1_VERIFICATION.md). F1 is not signed off.
- **Authorization Scope:** `Scope::BuildWorkspace` (explicit, time-bounded, workspace-bound, separate from `Scope::ExecuteRuntime`)
- **Backend-Generated Project & Staging Model:**
  - `generate_restricted_sdk_csproj(assembly_name, cs_rel_paths)` generates a minimal `<Project Sdk="Microsoft.NET.Sdk">` with `<EnableDefaultCompileItems>false</EnableDefaultCompileItems>` and `<RestorePackagesWithLockFile>false</RestorePackagesWithLockFile>`.
  - `validate_restricted_sdk_csproj_text(project_dir, csproj_text)` rejects `Directory.Build.props`, `Directory.Build.targets`, `Directory.Packages.props`, `NuGet.Config`, `global.json`, `<Import>`, `<UsingTask>`, `<Analyzer>`, `<PackageReference>`, `<PackageDownload>`, `<ProjectReference>`, `<Reference>`, `<Exec>`, `<PreBuildEvent>`, `<PostBuildEvent>`, `<MSBuild>`, `<Target>`, `<AdditionalProbingPaths>`, `<RestoreSources>`.
  - Staging uses backend-generated unpredictable `csb_prev_*` / `csb_stg_*` identifiers (`BCryptGenRandom`), reparse/hardlink/prefix/traversal checks, `FILE_SHARE_READ` + no-delete directory locks, and containment-verified cleanup (`safe_cleanup_build_staging`).
  - Build command invokes verified `dotnet.exe` inside Job Object containment for controlled offline asset preparation (`dotnet restore --configfile ...` with `<packageSources><clear /></packageSources>`, empty `NUGET_PACKAGES`, isolated `USERPROFILE`/`APPDATA`/`LOCALAPPDATA`) followed by `dotnet build --no-restore`, durable `build_runs` outcome recording, startup reconciliation, and recovery blocking.
- **Typed Tauri Commands (Active in 45-entry ACL):**
  - `build_workspace_preview`, `build_workspace_run`, `build_workspace_cancel`

---

## 2. External Debugger Proposal (`debugpy` & `netcoredbg`)

- **Current Production Gate:** `NETCOREDBG_DEBUGGER_ENABLED = false`; `EXTERNAL_DEBUGGER_ENABLED = false`; debugpy remains false. The production Tauri DAP handler has no qualified bounded request deadline, durable command/session recovery, or demonstrated process-tree containment. Do not use stdio feasibility as proof of command-path qualification.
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

**Current Production Gate:** `EXTERNAL_BATCH_ENABLED = false`. The current Tauri handler's sequential per-item execution does not establish durable batch/item linkage, atomic per-item artifact-bound batch consent, shared global concurrency, or restart recovery. Do not use the in-memory service model or previous real-window happy-path script as qualification evidence.

- **Scope & Persistence:** Reuse `batch_runs` / `batch_items` with explicit per-item authoritative preview IDs and single-use `runtime_consents` rows; no wildcard or multi-item implicit consent.
- **Collision & Failure Policy:** Support `fail`, `skip`, and `stop` policies; isolate each item in its own per-execution staging directory and Job Object; halt batch immediately on `UNKNOWN` / `recoveryRequired = true` or cancelled state.
- **Containment & Concurrency:** Strict sequential or bounded-worker pool (`max_concurrent <= 2`), zero CorelDRAW COM contact, zero Node `--inspect`.
