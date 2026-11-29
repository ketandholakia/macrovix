# Phase 1 — Foundation implementation plan

**Status: Implementation in progress; prerequisite gate passed.** [ADR-031](adr/ADR-031.md) closes Phase 0. All five smoke tests passed before the first production slice. Live CorelDRAW activation requires separate approval. Phase 1 delivers mock and qualified read-only handshakes, not artwork mutations or macro execution.

## Toolchain proposal

Exact pins are review candidates verified against upstream release metadata, not an exercised integration build. Sources: [Tauri Windows prerequisites](https://v2.tauri.app/start/prerequisites/), [Rust stable manifest](https://static.rust-lang.org/dist/channel-rust-stable.toml), [Node release index](https://nodejs.org/dist/index.json), [pnpm installation](https://pnpm.io/installation), [VS 2022 release history](https://learn.microsoft.com/en-us/visualstudio/releases/2022/release-history), [Build Tools components](https://learn.microsoft.com/en-us/visualstudio/install/workload-component-id-vs-build-tools?view=vs-2022), [WebView2 distribution](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution), [.NET support](https://dotnet.microsoft.com/en-us/platform/support/policy/dotnet-core). JavaScript tarball versions and engine/peer requirements were checked in [npm metadata](https://registry.npmjs.org/); Rust package release and MSRV metadata in [crates.io](https://crates.io/).

| Component | Pin / policy | Local prerequisite or compatibility |
|---|---|---|
| Rust and Cargo | Rust **1.100.1**, `x86_64-pc-windows-msvc`; use the Cargo payload from that exact toolchain (`0.101.0`, `3acc79c0c` in the distribution manifest); `rustfmt`, `clippy`. | Missing. Tauri/tauri-build MSRV 1.92; SQLx pin below requires 1.94. Record actual `cargo --version` on installation; don't install standalone Cargo. |
| MSVC | VS 2022 Build Tools **17.14.45** (`17.14.37906.3`), v143 x64/x86 tools (14.44 family); capture `cl /Bv` and retain the approved installer catalog/layout in build metadata. | No `cl`, `msbuild`, or `vswhere` found. Require compiler/linker smoke test in x64 developer shell. |
| Windows SDK | **10.0.26100.0** SDK family via explicit build component for developer/CI repeatability; record installed servicing version and build with `WindowsSDKVersion` set through the developer environment. | Local **10.0.28000.0** headers/libs present but no qualified compiler; coexist with pinned SDK, no removal. |
| WebView2 | Microsoft Evergreen, record installed version for smoke evidence; **158.0.4370.45** observed. | Installed. Recheck registered runtime; don't pin or downgrade Evergreen. Use fixed test browser builds separately only if needed. |
| Node / pnpm | Node **26.13.1** x64 (Lithium LTS), npm **11.20.0** bundled; pnpm **12.23.0**. | Exact Node/npm present; pnpm and Corepack absent. Use npm to provision exact pnpm; record `packageManager` and engine policy, don't rely on Corepack. |
| Tauri 2 | `tauri` **2.13.0**, `tauri-build` **2.8.0**, `@tauri-apps/api` and `@tauri-apps/cli` **2.13.0**. | Windows/MSVC and WebView2 mandatory; CLI Node floor satisfied. Pin separately; version numbers need not match across crates. |
| UI / frontend test | `react` / `react-dom` **19.3.1**, `typescript` **6.0.3**, `vite` **8.4.0**, `@vitejs/plugin-react` **6.3.0**, React/DOM types **19.3.3 / 19.3.0**, Node types **26.6.11**, Vitest **5.1.2**, Playwright **1.65.1**. | Vite/plugin require `^20.19.0 || >=22.12.0`; Vitest supports Vite 8 and Node ≥26. React DOM's React peer matches. Tauri API 2.13.0 declarations require `ESNext.Disposable` alongside ES2022 and DOM in the strict TypeScript configuration. |
| Rust services / persistence | Tokio **1.54.1**, SQLx **0.9.1** SQLite with bundled SQLite (capture engine version from lock/build), tracing **0.1.44**. | Resolve/check the full transitive graph and features in first slice. Avoid build-time reliance on a developer database. |
| .NET | SDK **10.0.404** x64, repo `global.json` already disables roll-forward; production bridge target `net10.0-windows`, x64. | Installed. No reinstall. Verify SDK and installed runtime; defer packaging/runtime distribution choice to review of size, servicing and redistribution. |

Pin future direct dependencies before use. Check in `rust-toolchain.toml`, `Cargo.lock`, Node and pnpm pins, `pnpm-lock.yaml`, and .NET lock/central versions when production projects exist. Use locked restore/install in CI, no floating scaffolding command, review security advisories and licenses including interop. UI libraries outside the foundation can be pinned when their slices start.

### Approved installation commands — administrator action required

Run the Microsoft block in an operator-opened **Administrator PowerShell**. The automation shell must stop rather than invoke UAC. The exact bootstrapper was checked against Microsoft's release history and its downloaded file had a valid Microsoft signature and SHA-256 `310C13B8238876AFB4E823A91112230EE2D2C5A45C431D4062AF7AADEDFF9C4C`. If setup requires restart (`3010`), stop and let the operator schedule it. Run the Rust/pnpm block from the normal developer account after the administrator step. Record installed components for repeatable CI; verify the selected SDK because vendor servicing can update the component.

```powershell
# Windows build prerequisites (in approved elevated PowerShell)
$vs = Join-Path $env:TEMP 'vs_BuildTools-17.14.45.exe'
$vsUri = 'https://download.visualstudio.microsoft.com/download/pr/95995f57-8355-4ff5-8d90-a7e1669fb3b3/310c13b8238876afb4e823a91112230ee2d2c5a45c431d4062af7aadedff9c4c/vs_BuildTools.exe'
Invoke-WebRequest $vsUri -OutFile $vs
$expectedVsHash = '310C13B8238876AFB4E823A91112230EE2D2C5A45C431D4062AF7AADEDFF9C4C'
if ((Get-FileHash -LiteralPath $vs -Algorithm SHA256).Hash -ne $expectedVsHash) { throw 'Unexpected installer hash' }
$signature = Get-AuthenticodeSignature $vs
if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') { throw 'Unexpected installer signature' }
$vsResult = Start-Process $vs -ArgumentList '--add','Microsoft.VisualStudio.Workload.VCTools','--add','Microsoft.VisualStudio.Component.VC.Tools.x86.x64','--add','Microsoft.VisualStudio.Component.Windows11SDK.26100','--passive','--wait','--norestart' -Wait -PassThru
if ($vsResult.ExitCode -notin 0,3010) { throw "Build Tools setup failed: $($vsResult.ExitCode)" }
# If 3010, plan a normal restart before building.

# Developer PowerShell, using the official rustup payload provided by WinGet
winget install --exact --id Rustlang.Rustup --source winget
# Reopen the shell if needed before running:
rustup toolchain install 1.100.1-x86_64-pc-windows-msvc --profile minimal --component rustfmt --component clippy
rustup run 1.100.1-x86_64-pc-windows-msvc rustc -Vv
rustup run 1.100.1-x86_64-pc-windows-msvc cargo -V
npm install --global pnpm@12.23.0
pnpm --version
```

On a fresh approved host only: `winget install --exact --id OpenJS.NodeJS.LTS --version 26.13.1 --source winget` if catalog retains the version; otherwise use the [pinned official x64 MSI](https://nodejs.org/dist/v26.13.1/node-v26.13.1-x64.msi) and verify against its [published hashes](https://nodejs.org/dist/v26.13.1/SHASUMS256.txt). If WebView2 is absent, `winget install --exact --id Microsoft.EdgeWebView2Runtime --source winget`; preserve Evergreen updates. If .NET is absent, use the [10.0.404 x64 SDK installer](https://dotnet.microsoft.com/en-us/download/dotnet/thank-you/sdk-10.0.404-windows-x64-installer) with Microsoft signature and published hash verification. No system installs were performed during planning. In a fresh `cmd.exe`, call `VC\Auxiliary\Build\vcvarsall.bat amd64 10.0.26100.0 -vcvars_ver=14.44` from the discovered Build Tools installation. Record compiler (`cl /Bv`), linker and SDK from that shell and build a tiny Rust MSVC executable before proceeding.

## Proposed repository layout

Create only as needed, following [target repository structure](../REPOSITORY_STRUCTURE.md):

```text
apps/studio/{src,src-tauri}/                 # React views and narrow Tauri commands
packages/protocol/                         # generated TS types and validators
crates/{platform-core,ipc-client,bridge-manager,security,database}/
native/MacroVix.sln
native/src/{MacroVix.Bridge,MacroVix.Interop}/
contracts/                                 # canonical schemas and shared fixtures
migrations/
tests/{contract,integration,e2e,security,mock-corel}/
tools/{codegen,compatibility-runner}/       # Phase 0 remains standalone
scripts/{bootstrap,doctor,dev,build,test,verify}.ps1
.github/workflows/
```

UI calls narrow Tauri commands; Rust owns policy, process lifecycle, data and trust. A production C# host owns COM and only emits DTOs. Keep interop in build-specific adapter projects; mock builds without a Corel install. Use locally installed or separately reviewed bindings, no unapproved SDK assembly distribution. Select by discovered install/architecture/type-library identity and verified operations, not marketing year. Production exposes no `RunMacro`, rectangle, VBE source, recording or Companion operation in Phase 1. See [ADR-025–031](adr/ADR-031.md).

## Sequenced delivery and acceptance

| Seq. | Task | Deliverable and measurable acceptance |
|---|---|---|
| 01 | Monorepo foundation | Add pnpm/Cargo workspaces and targeted .NET solution; fresh checkout restores all three with exact versions and locks; Phase 0 still builds independently. |
| 02 | Tauri desktop | One Windows x64 window, explicit local content/CSP and minimal invoke permissions. Launch/close with Corel absent; test that disallowed command and remote navigation are denied. |
| 03 | React + TypeScript | Strict TS status surface with checking/connected/disconnected/denied/unsupported/error and clearly labelled mock/native; component tests exercise transitions and keyboard/focus accessibility. |
| 04 | Rust services | Thin UI and IPC adapters around typed core interfaces; fake dependencies test success, denial and unavailable endpoints without WebView or Corel. |
| 05 | Shared protocol | Extend existing JSON Schema 2020-12 for `system.handshake/health`, `corel.discover/connect/disconnect/capabilities` as needed. Generate TS/Rust/C# types and validate at ingress; golden cross-language accept/deny fixtures, deterministic generation, no drift. Keep prior typed outcomes and contract tests. |
| 06 | Production .NET host | Separate executable with bounded message-pumped STA and late load of a qualified adapter; standalone build with no Corel dependency for host/mock tests. Exercise version normalization, balanced ref release and cleanup errors without claiming native results; exact build/process proof on authorized run. |
| 07 | Windows named-pipe IPC | Rust launches and identifies its own child, ACL restricted to user, rejects remote clients, binds a per-launch secret via protected inherited handles (not args/env/logs). Mutually authenticate handshake with fresh nonce, both identities and protocol version in a role-separated transcript; use constant-time verification. Frame limits per [IPC contract](IPC_PROTOCOL.md); reject bad auth, replay, wrong process, version mismatch, oversize/truncated frames and timeouts before dispatch. |
| 08 | Bridge lifecycle | Bounded startup, connect/disconnect, backpressure, crash and restart. Integration tests verify owned-child shutdown, rejection of stale generation, no implicit native reconnection/activation, no termination of CorelDRAW, and no mutation replay. |
| 09 | Mock Corel bridge | Separate deterministic scenarios over the same pipe/contracts: success, version mismatch, unsupported, denied, timeout and crash; tests run without installed CorelDRAW. Mock capability/output carries explicit mock provenance. |
| 10 | Capability registry | Default deny; provenance includes exact install/adapter, evidence and verified/unsupported/unknown state per operation. Test unknown build and missing adapter stay offline, disconnect invalidates generation-bound data, and approval cannot override unavailable capabilities. |
| 11 | SQLite + migrations | Rust-owned settings/trust and minimal audit/storage; transactional checked migrations, schema version and retry/reopen. Run empty/previous-schema upgrades and forced failure; unchanged usable data after rollback. |
| 12 | Settings | Typed defaults/scopes and validated atomic updates, reload survives restart, invalid values rejected. Secrets via OS-backed storage if needed; bridge launch secret only in memory/protected channel. |
| 13 | Logging/diagnostics | Correlate RPC, process and session generation with classified outcomes and elapsed times; rotate/bound local logs; redaction tests prove no tokens, source or sensitive paths in exported defaults. |
| 14 | Workspace trust | Restricted by default. Separate trust from scoped, expiring authorization; deny stale, revoked or wrong workspace/scope; canonical containment and reparse checks. Test native-disabled and untrusted cases before transport dispatch. Native calls are not sandboxed by policy. |
| 15 | Developer scripts | Doctor reports distinct missing/incorrect tools without installing or activating. Dev/build/test/verify are fail-fast and reproducible; clean Windows checkout can run mock workflow from documented commands. |
| 16 | Automated testing | Preserve 141 checks; add targeted Rust, WebView, .NET, integration and security fixtures including one mock end-to-end. Use Playwright for browser UI against mock and a separate actual Windows/WebView2 smoke; don't conflate them. |
| 17 | CI foundation | Windows pinned runner image/manifest and action revisions, locked restores, checksums/caches keyed by lockfiles; gates `pnpm lint/typecheck/test`, `cargo fmt/clippy/test`, `dotnet build/test`, schema drift, Phase 0 regression. No Corel/install or native claims in ordinary CI; segregate later licensed manual native lane. |

**Build order:** Pass the prerequisite gate, then 01/05; add the minimum doctor checks from 15 to keep the workspace reproducible. Build 04/11/12/14 (core, persistence and trust), 07/09/08 (IPC, mock and lifecycle), 10 (capabilities), 02/03 (desktop and frontend), then complete 13 and 06 (structured diagnostics and production host). Introduce the minimum diagnostics at each boundary; complete 15/16/17 alongside runnable slices. No new task IDs are required.

**Prerequisite gate:** In a verified x64 Developer Command Prompt or PowerShell with the x64 developer environment loaded, record `where.exe cl`, `where.exe link`, `cl /Bv`, SDK include/lib paths and `rustup show`. Compile and run isolated minimal x64 Rust and C++ executables (the C++ fixture uses a Windows SDK header and links against the installed SDK); verify `dotnet --info` and build and run an x64 .NET program; compile strict TypeScript using the approved version and run its output with Node; build and open a pinned Tauri window with React content, confirm WebView2 rendering and clean exit. These are prerequisite fixtures outside the production workspace. Check `pnpm --version` and the WebView2 registration before the Tauri run. Record each command, exit code and observation; none of the five can be waived by inventory alone.

**Final native handshake procedure (future, separately authorized):** After the mock/security gates and production host build, record the exact artifact hashes and the discovered executable/registration on the approved baseline. Take an independent running-process census and explicitly select the already-running target by PID and creation time. Start the owned bridge through Studio/Rust, verify the authenticated/versioned handshake, request read-only discovery, then authorize one connect using a named attachment strategy (report that local-server COM activation may start a process if that strategy is chosen). Require matching executable, PID/creation time, HWND owner, user/session, normalized build and a live message-pumped STA before reporting capabilities. Record native capability provenance, then request disconnect and verify no unexpected processes, zero dispatched mutations, reference release, filter restoration and normal STA teardown. Compare the final census and retain structured evidence. Stop on ambiguity, timeout or cleanup failure without retrying activation or killing CorelDRAW. The exact production invocation commands will come from the tested implementation.

**Remaining approvals:** approve any incompatible or unavailable pin substitution before adopting it. Separately authorize the live handshake after the mock/security gates. Commit/push or release requires separate authorization.
