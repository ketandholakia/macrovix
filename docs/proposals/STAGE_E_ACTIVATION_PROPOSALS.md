# Stage E Activation Proposals (INACTIVE — Awaiting Operator Approval)

All capabilities below remain **DISABLED** and **NOT** activated in the production 39-entry ACL or production migration chain.

## 1. Production Python Activation Procedure
1. **Schema gate:** Approve and register [0009_python_runtime_support.sql](0009_python_runtime_support.sql) into `migrations/` (`'python'` in `runtime_consents` and `execution_runs`).
2. **Binary pinning:** Pin `python.exe` SHA-256 (`31FE10B4ED82A2F960AF0EF9931F46A4B84FF286F8B6FFD9DEE098CF4F10F17F`, Python 3.13.16 x64, valid PSF Authenticode).
3. **Gate flip:** Flip `PYTHON_WORKSPACE_EXECUTION_ENABLED` to `true` and wire `execution_run_workspace_python` in `execution_commands.rs` using `analyze_py_dependency_closure`, `StagedWorkspacePython`, `-E -s -B` isolated flags, minimal `ContainedWorker` env block, `Scope::ExecuteRuntime`, `AuthoritativeExecutionPreview`, and Job Object containment.
4. **Explicit boundary:** Static import analysis does not prevent arbitrary runtime filesystem or network access; scripts run with operator-account privileges.

## 2. Controlled C# Production Build Authorization Architecture
- **Separate authorization:** Introduce `Scope::BuildWorkspace` (separate from `Scope::ExecuteRuntime`) and typed `build_run` / `build_cancel` / `build_status` commands (requires separate ACL approval above 39).
- **Restricted SDK profile:** Require `Microsoft.NET.Sdk` with `net10.0`, zero `<Import>`, `<UsingTask>`, `<Analyzer>`, `<PackageReference>`, `<ProjectReference>`, `<Exec>`, `Directory.Build.props`, `Directory.Build.targets`, or `NuGet.Config` anywhere in project/workspace ancestors.
- **Offline containment:** Run `dotnet build --no-restore -m:1 -p:UseSharedCompilation=false` inside a Job Object with disposable `TEMP`/`TMP`/`USERPROFILE`/`LOCALAPPDATA`/`NUGET_PACKAGES`. `--no-restore` alone does **not** prevent build-time code execution; profile validation is mandatory.
- **Post-build separation:** Build outputs are hashed and require a separate `AuthoritativeExecutionPreview` + operator approval before `execution_run`.

## 3. External Debugger Production Authorization Proposal
- **Scope & targets:** Prebuilt `.NET` via `netcoredbg 3.2.0-1092` (explicitly noting `netcoredbg.exe` `23FC8028...` is **unsigned upstream**) and Python `.py` via `debugpy 1.8.22` (noting `debugpy.adapter` opens an **internal `127.0.0.1` loopback socket** between adapter and debuggee even when studio-to-adapter uses stdio).
- **Controls:** Require `Scope::DebugExternal`, artifact-bound launch preview, source revision binding, `<= 32` breakpoints, session-scoped frame/variable references, bounded DAP frames (`256 KiB`), Job Object containment of adapter + debuggee tree, durable `UNKNOWN` recovery, and explicit refusal of `evaluate`, `setVariable`, arbitrary attach-to-process, Node `--inspect`, and native VBA debugging.

## 4. External Batch Execution Proposal
- **Per-item binding:** Every batch item carries its own artifact path/SHA-256, dependency manifest SHA-256, canonical arguments, and single-use `runtime_consents` row, previewed in an explicit batch `AuthoritativeExecutionPreview`.
- **Execution & recovery:** Bounded concurrency (`<= 2` active workers), live cancellation, `fail`/`skip` collision policies, partial completion tracking, durable `batch_runs` + `batch_items`, `UNKNOWN` outcome preservation, workspace-level recovery blocking, and zero automatic replay of uncertain items.
