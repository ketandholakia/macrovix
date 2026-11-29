# Phase 0 evidence log

Status: Complete. This log distinguishes inventory, schema tests and native qualification.

## 2026-11-28 — Repository and prerequisites

| Check | Observed result |
|---|---|
| `git status --short --branch` and `Test-Path -LiteralPath` for `.git` at the workspace and its ancestors | Git reports no repository; `.git` was absent at each checked path. Initialization awaits canonical-location confirmation. |
| `Get-CimInstance Win32_OperatingSystem`, `$PSVersionTable.PSVersion` | Windows 11 Pro build 26300 x64; PowerShell 7.7.0. |
| `Get-Command dotnet` and standard SDK locations | No usable SDK found. [Microsoft policy](https://dotnet.microsoft.com/en-us/platform/support/policy/dotnet-core) and [release metadata](https://builds.dotnet.microsoft.com/dotnet/release-metadata/10.0/releases.json) identify supported LTS SDK 10.0.404 x64 (runtime 10.0.15; LTS support through November 14, 2028). No installer was run. |
| `reg.exe query`, executable file version, `Get-Process -Name CorelDRW` | Graphics Suite 2021 x64 build 23.5.0.506 with VBA component; process observed in the shell's Windows session. `CorelDRAW.Application.23` maps to CLSID `{6A5C0002-73E0-4955-850D-3E7D59090A50}`. Its x64 class registration points to the matching executable. Registered typelib GUID `{FBF4300F-D921-11D1-B806-00A0C90646A9}` has 17.1 and 17.5 registry entries pointing to the same installed file. No file typelib metadata or live automation was verified by this inventory. |

## 2026-11-28 — Phase 0 contract corrections

Command: `pwsh -NoProfile -File tests/contract/Test-Phase00Contracts.ps1`.

Result: exit 0; **37 fixtures passed**, including mm/in/pt input, missing and wrongly typed targets, invalid generations, invalid dimensions, VBA target enforcement, generation-scoped events, required RPC outcome data and rejection of retryable unknown or failed outcomes. An earlier draft used a binary64 bound that PowerShell's JSON Schema engine rejected while parsing the schema. The checked-in schema delegates representability/finite conversion to the ingress runtime; the fixture rejects the nonnumeric JSON representation of infinity. Runtime tests must cover numeric exponent overflow/underflow and target coherence. The result qualifies neither COM nor any CorelDRAW capability.

All 15 current schema files parsed as strict JSON and declared Draft 2020-12; all 30 README link targets resolved.

## 2026-11-28 — Standalone type-library metadata

In PowerShell 7.7.0 x64, from the workspace:

```powershell
$root = 'C:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Programs64\TypeLibs'
$files = @((Join-Path $root 'CorelDRAW.tlb'), (Join-Path $root 'VGCoreAuto.tlb'))
.\tools\compatibility-runner\Get-TypeLibraryEvidence.ps1 -LiteralPath $files |
    Select-Object Name, Id, Version, SystemKind, @{Name='TypeCount'; Expression={$_.Types.Count}}
```

| File | Library | File GUID | File version | System kind | Extracted types |
|---|---|---|---|---|---:|
| `CorelDRAW.tlb` | `CorelDRAW` | `{FBF4300F-D921-11D1-B806-00A0C90646A9}` | 23.5 | `SYS_WIN64` | 419 |
| `VGCoreAuto.tlb` | `VGCore` | `{95E23C91-BC5A-49F3-8CD1-1FC515597048}` | 23.5 | `SYS_WIN64` | 729 |

Result: exit 0, both files returned type names and the first GUID matched the COM registration. `README.md` was rejected by the probe as a non-TLB input. CorelDRAW PID 7272 was unchanged before and after. `LoadTypeLibEx` used `REGKIND_NONE`, and the probe released the library references. The file reports decimal version 23.5; the corresponding `17.5` registry key uses hexadecimal components. This evidence is **extracted** metadata only; no live server instance or member was invoked.

## 2026-11-28 — Authorized Git and .NET setup

- `git init -b main`, `git rev-parse --show-toplevel`, `git status --short --branch`, and `git remote -v`: canonical root `D:/ketan/github/macrovix`, unborn `main`, no staged files or remote. `git check-ignore -v` matched the probe `bin/`, `obj/`, and local evidence output. The final candidate-path and content scan checked 97 untracked candidates and found zero matches for common credential and generated-file patterns; 27 build artifacts were ignored. The scan is not a proof that a file contains no secrets.
- Verified the installer on the [Microsoft Windows x64 download page](https://dotnet.microsoft.com/en-us/download/dotnet/thank-you/sdk-10.0.404-windows-x64-installer) and in [official LTS release metadata](https://builds.dotnet.microsoft.com/dotnet/release-metadata/10.0/releases.json). The SHA-512 matched (`c86b0aeb8c5ce0cd6dd290fb2b10bb112302d849d05cbcbcbc0ed4e5a15f66d1376e05bc77910bf66580d6a779390ec863e2bd6e51e7e21880d587b8b30c7b08`). Authenticode was `Valid`, signer `CN=.NET, O=Microsoft Corporation`; the signed product metadata names `Microsoft .NET SDK 10.0.404 (x64)`. The outer bootstrapper PE machine was `0x014C` (x86); the official bundle RID is `win-x64` and the installed host independently confirmed x64.
- Installer `/install /quiet /norestart` returned exit 0. `dotnet --version`: `10.0.404`. `dotnet --info`: SDK `10.0.404`, host x64 `10.0.15`, RID `win-x64`, no installed workloads or other architectures, repository `global.json` recognized. `dotnet --list-sdks`: `10.0.404 [C:\Program Files\dotnet\sdk]`. Existing agent shells may need the absolute executable path.
- The first SDK invocation reported creating its default ASP.NET Core HTTPS development certificate. It was not explicitly trusted; subsequent builds ran with certificate generation disabled. No CorelDRAW security settings were changed.

## 2026-11-28 — Read-only infrastructure and live attempt

```powershell
$dotnet = 'C:\Program Files\dotnet\dotnet.exe'
$env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
$env:DOTNET_GENERATE_ASPNET_CERTIFICATE = 'false'
& $dotnet build tools/compatibility-runner/ReadOnlyProbe/ReadOnlyProbe.csproj -warnaserror
$probe = './tools/compatibility-runner/ReadOnlyProbe/bin/Debug/net10.0-windows/ReadOnlyProbe.exe'
& $probe diagnose
& $probe discover
& ./tests/compatibility/Test-ReadOnlyProbe.ps1 -ProbePath $probe
# Recorded live command. Do not repeat without review of the identity blocker.
& ./tests/compatibility/Test-ReadOnlyProbe.ps1 -ProbePath $probe -CorelProcessId 7272
```

- SDK build succeeded, zero warnings/errors. Non-attach suite passed five checks: x64 diagnostic, real Windows work message received on a dedicated COM STA, invalid PID rejected, live registry/executable discovery, and non-Corel PID rejected before ROT lookup. The standalone run reported caller thread 24848, STA thread 28184, managed `STA`, COM `MainSta`, `PostedMessageReceived: true`. These thread IDs describe the diagnostic, not a successful CorelDRAW attach.
- Discovery resolved `CorelDRAW.Application.23`, registration CLSID and type library matching the inventory, and the registered executable's AMD64 PE and build. Compile-time members were checked against the locally installed Corel interop assembly. The tool uses the installed assembly for the laboratory build; its output is not redistributable under this plan.
- The OS reported PID **7272**, Windows session **1**, process start `2026-11-27T12:17:43.4071010Z`, and `CorelDRW.exe` at the registered x64 path. OS `MainWindowHandle` was **3213616**. That is not the COM application's HWND.
- **Attempt 1 failed** at `rot-lookup`, exit 1, `ACTIVE_OBJECT_UNAVAILABLE`. The probe reached the branch for COM return `MK_E_UNAVAILABLE` (`0x800401E3`). The initial JSON printed generic `0x80131500` from the diagnostic wrapper; the wrapper now preserves the native HRESULT. The revised diagnostic was rebuilt and the non-attach suite passed; it was deliberately not retried against CorelDRAW.
- **Attempts 2 and 3 skipped** under the explicit stop condition. No object was obtained; therefore `AppWindow.Handle` could not establish COM PID identity. The process was still running with the same PID and start time after the failure. No launch, document enumeration, live object reference release, rectangle, VBA, or optional integration was tested. The enclosing STA always balances its own COM initialization, including this failure path.
- Contract suite rerun: **37 passed**. Primary-tier and mutation tests skipped. No fallback for live attachment has been approved.

## 2026-11-28 — Attachment recovery

| Observation | Result |
|---|---|
| `ReadOnlyProbe discover`; `reg.exe query` with `/reg:64` | `CorelDRAW.Application.23` → `{6A5C0002-73E0-4955-850D-3E7D59090A50}`. `LocalServer32`: `"c:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Programs64\CorelDRW.exe" /Automation`. That executable is AMD64, product version `23.5.0.506`. Registration still points to the installed CorelDRAW typelib under hexadecimal registry version `17.5`. |
| `ReadOnlyProbe snapshot`; independent PowerShell/CIM process checks | Initially **zero** CorelDRAW processes. Before the retry a new matching PID, **28228**, was observed, creation time `2026-11-28T00:13:40.7073024Z`, executable `C:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Programs64\CorelDRW.exe`. Both probe and target were x64, session 1, same user SID (RID 1001), non-elevated, medium integrity (`S-1-16-8192`). Historical PID 7272 was not reused. |
| `ReadOnlyProbe rot-diagnose` | `SUCCEEDED`, stage `rot-enumeration`: **0** visible monikers, not capped, **0** objects bound, both before the new process appeared and afterward with PID 28228 verified still running. The later census reported caller thread 33260, worker 22192, managed `STA`, COM `MainSta`, and `PostedMessageReceived: true`. This is the probe's visible table, not a machine-wide assertion. |
| Authorized live retry | `Test-ReadOnlyProbe.ps1 -ProbePath $probe -CorelProcessId 28228` performed one `GetActiveObject` call with pinning to the fresh process creation time. Exit 1, stage `rot-lookup`, `ACTIVE_OBJECT_UNAVAILABLE`, HRESULT `0x800401E3`. Caller thread 31764; worker 32632, managed `STA`, COM `MainSta`, posted work observed. No second attempt: stopped at first failure. No COM application object and therefore no COM-derived HWND/owner, document enumeration or application-property evidence. No process was launched or terminated by the probe. |
| Local-server activation | Compiled and simulated. CLI checked without the launch-risk flag: exit 2, `arguments` / `ACTIVATION_AUTHORIZATION_REQUIRED`. `CoCreateInstance` was **not called**. |

The confirmed cause of both call failures is that `GetActiveObject` returned `MK_E_UNAVAILABLE` for that CLSID in the calling OLE context. The retry rules out a mismatch between the selected process and probe in the measured Windows user, session, elevation, integrity and architecture. It does not establish the prior process's token context, whether focus had switched, whether this instance registered an active object, or whether any such registration was visible. Registration timing/focus and how the instance registered itself remain hypotheses. Neither result proves CorelDRAW incompatibility.

Microsoft's [`GetActiveObject`](https://learn.microsoft.com/en-us/windows/win32/api/oleauto/nf-oleauto-getactiveobject) and [`CoCreateInstance`](https://learn.microsoft.com/en-us/windows/win32/api/combaseapi/nf-combaseapi-cocreateinstance) documentation was reviewed. The two supplied Corel SDK URLs returned an interstitial rather than their article bodies. Actual member verification used the installed `VGCoreAuto.tlb` (23.5 x64) and compile-time declarations from the installed interop assembly. The extractor, with `REGKIND_NONE`, confirmed the `PROPERTYGET` entries `IVGApplication.AppWindow/Version/Name/Documents`, `IVGAppWindow.Handle`, `IVGDocument.Pages`, `IVGPage.Layers`, and `Count`/`Item` on `IVGDocuments`, `IVGPages` and `IVGLayers`. The installed interop assembly declares `Handle` as `Int32`. This establishes the members' presence without proving live behavior.

Build/test commands and results:

```powershell
& 'C:\Program Files\dotnet\dotnet.exe' build tests/compatibility/ReadOnlyProbe.PolicyTests/ReadOnlyProbe.PolicyTests.csproj -warnaserror
& ./tests/compatibility/ReadOnlyProbe.PolicyTests/bin/Debug/net10.0-windows/ReadOnlyProbe.PolicyTests.exe
$probe = './tools/compatibility-runner/ReadOnlyProbe/bin/Debug/net10.0-windows/ReadOnlyProbe.exe'
& ./tests/compatibility/Test-ReadOnlyProbe.ps1 -ProbePath $probe
pwsh -NoProfile -File tests/contract/Test-Phase00Contracts.ps1
```

- Build: exit 0, zero warnings/errors. Simulated policy: **14 passed**. Standalone infrastructure checks: **5 passed**. Contract fixtures: **37 passed**. The rejected activation CLI preflight was checked separately. No live application identity, document enumeration, or Corel RCW lifetime was verified by these runs.

### Activation procedure — before live authorization

Only consider this after a fresh ROT trial with the pre-existing instance fails, and after the operator explicitly accepts the risk that COM can launch another CorelDRAW process. Keep the same user, session, and security settings. Use `ReadOnlyProbe discover` to verify the CLSID and executable and `ReadOnlyProbe snapshot` to choose the explicit, already-running lab process. Pass its freshly emitted PID and `StartedUtc` value verbatim:

```powershell
$snapshot = (& $probe snapshot | Out-String | ConvertFrom-Json -DateKind String)
# Set $selectedLabPid explicitly after reviewing $snapshot.Result.CorelDraw.
$target = $snapshot.Result.CorelDraw | Where-Object Id -eq $selectedLabPid
if (-not $target) { throw 'Select an already-running verified lab process.' }
& $probe activate $target.Id $target.StartedUtc --allow-local-server-activation
```

The probe performs one `CoCreateInstance` call for CLSID `{6A5C0002-73E0-4955-850D-3E7D59090A50}`, `CLSCTX_LOCAL_SERVER` (`4`), `IID_IUnknown`, on its dedicated STA. It records before/after PID and creation-time snapshots and the HRESULT. A new CorelDRAW process, vanished/stale target, missing/wrong window owner, or build mismatch rejects the connection. The probe only releases acquired references; any newly started process is left alone. Only a verified original process is eligible for the approved read-only enumeration. No retries or mutations.

## 2026-11-28 — Single authorized live activation

The operator authorized exactly one call. A fresh preflight verified the 64-bit registry and selected the only running CorelDRAW process. The call used the observed values below; they are historical and must not be reused.

```powershell
& $probe activate 28228 '2026-11-28T00:13:40.7073024Z' --allow-local-server-activation
```

| Check | Live result |
|---|---|
| Request | `CorelDRAW.Application.23`, CLSID `{6A5C0002-73E0-4955-850D-3E7D59090A50}`, `CLSCTX_LOCAL_SERVER` (`4`), `IID_IUnknown` (`{00000000-0000-0000-C000-000000000046}`). One `CoCreateInstance` call. |
| Selected process | PID **28228**, created `2026-11-28T00:13:40.7073024Z`, `C:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Programs64\CorelDRW.exe`, file product build `23.5.0.506`, AMD64, session 1, same Windows SID as probe, non-elevated, medium integrity (`S-1-16-8192`). `LocalServer32` resolved to this path with `/Automation`. |
| Process snapshots | Preflight, before `CoCreateInstance`, after `CoCreateInstance`, and post-exit each showed the single PID **28228** with unchanged creation time. No additional CorelDRAW process or unexpected application behavior was observed by the probe. |
| Activation result and timing | Native HRESULT **`0x00000000` (`S_OK`)**; call took **6.7137 ms**. Harness process 33748 started at `2026-11-28T00:22:28.6644107Z`; elapsed **332.987 ms** with a 30-second watchdog. The watchdog did not expire or terminate anything. |
| STA | Caller thread 26972, worker 34092, managed `STA`, COM `MainSta`, posted work message received. |
| Returned COM application | The result exposed `IVGApplication`; `AppWindow.Handle` returned HWND **3412422**, owned by PID **28228**. Fresh process identity matched the selected snapshot. |
| Application version and probe outcome | `Application.Version` returned the exact literal **`Version 23.5.0.506`**. The bare-string comparison failed closed at `application-metadata`: `CONNECTED_VERSION_MISMATCH`, application-level HRESULT `0x80131500`, exit **1**. The display string includes the expected build; the error is distinct from the successful activation HRESULT. |
| Enumeration and capability discovery | Name and document/page/layer enumeration were not reached. No native operational capabilities beyond the observed acquisition and property reads were qualified. Companion attachment remains unsupported by this probe; other native capabilities are unknown. |
| Disconnection | The AppWindow scope completed before the version read. The root scope unwound on rejection and the STA shut down; the probe exited and CorelDRAW remained running. The failure path did not emit a reference-release count, so no quantitative live release result or successful session-disconnect flag is claimed. |

The sole code change for the attempt was timing instrumentation around `CoCreateInstance`. Build passed with zero warnings/errors. All **56 existing checks** passed: 37 contracts, 5 non-attach infrastructure checks, and 14 simulated attachment policy checks. Raw local watchdog, snapshot and structured-output files were recorded outside the repository in `C:\Users\Ketan\AppData\Local\Temp\opencode\macrovix-phase00-activation-authorization-01`.

**Gate remains open:** one native acquisition and matching process identity, zero successful end-to-end read-only attachments against the three-attachment target. No retry, mutation, VBA/GMS call, or Phase 1 work. Review build validation before requesting a new live authorization.

## 2026-11-28 — Normalized version and three live read-only attachments

The initial failure above was a probe defect, not a failing `CoCreateInstance` call. `CorelVersion` preserves raw, normalized and expected values, accepts the observed `Version ` prefix case-insensitively, and compares parsed four-component `System.Version` values. Executable build validation stays separate. `SessionEvidence` now records owned-scope acquisition/release, cleanup errors, STA initialization/uninitialization/join, session outcome and process snapshots. The rejection path keeps its primary failure and reports cleanup separately.

**Pre-activation gate:** `dotnet build tests/compatibility/ReadOnlyProbe.PolicyTests/ReadOnlyProbe.PolicyTests.csproj -warnaserror` passed with zero warnings/errors. **81 automated checks passed**: 37 schema contracts, 5 non-attach infrastructure checks and 39 simulated policy/version/cleanup checks. The 25 additions comprise 19 version checks (including the exact historical regression and wrong-build rejection) and 6 cleanup checks. The cleanup checks use fake owned references on a real Windows STA; they are not CorelDRAW evidence.

**Authorized live batch:** verified `CorelDRAW.Application.23`, CLSID `{6A5C0002-73E0-4955-850D-3E7D59090A50}`, x64 `LocalServer32` at `C:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Programs64\CorelDRW.exe /Automation`, and file build `23.5.0.506` before each call. Each fresh probe received the PID and creation time from that attempt's process snapshot and called `CoCreateInstance` once with `CLSCTX_LOCAL_SERVER` and `IID_IUnknown`. The 30-second watchdog completed for every probe without killing anything.

| Attempt | Probe PID | STA OS thread | COM result | Activation / total probe | Application readback | Owned scopes | Outcome |
|---|---:|---:|---|---:|---|---|---|
| 1 | 9472 | 23040 | `S_OK` / `0x00000000` | 5.8854 ms / 368.845 ms | `CorelDRAW`; 0 documents | 3 acquired / 3 released; 0 errors | Exit 0, normal shutdown |
| 2 | 22324 | 29188 | `S_OK` / `0x00000000` | 4.9891 ms / 254.004 ms | `CorelDRAW`; 0 documents | 3 acquired / 3 released; 0 errors | Exit 0, normal shutdown |
| 3 | 22740 | 28568 | `S_OK` / `0x00000000` | 4.3962 ms / 245.081 ms | `CorelDRAW`; 0 documents | 3 acquired / 3 released; 0 errors | Exit 0, normal shutdown |

- Before, immediately after activation, after STA shutdown and in the independent post-probe snapshot, the only CorelDRAW process was PID **28228**, created `2026-11-28T00:13:40.7073024Z`. The final process retained the registered executable path, same SID, x64 architecture, interactive session 1, non-elevated token and medium integrity. The PID and HWND match the historical attempt because the same process was still running; neither value was reused as input from that earlier attempt.
- Every returned `IVGApplication.AppWindow.Handle` was **3412422**, owned by PID **28228**. Each independently reported raw `Version 23.5.0.506`, normalized `23.5.0.506`, expected `23.5.0.506`. The probe validated the owner before reading metadata or enumerating documents.
- Each distinct STA was `STA` / COM `MainSta`, processed the posted Windows message and recorded COM initialization, uninitialization and a normal thread join. The three owned scopes were the application, application window and documents collection. Disconnection was verified by structured evidence, not by process survival alone.
- **Verified:** locally activated read-only attachment, application metadata, document enumeration on an empty collection and clean disconnect on this Extended-tier installation. **Unverified:** page and layer traversal (no documents available), any mutation, VBA/GMS/VBE, UserForms, debugging, recording, native Companion integration and all Primary-tier installations. The probe has no Companion attachment route.
- Raw before/after snapshots, structured outcomes and watchdog logs are outside Git under `C:\Users\Ketan\AppData\Local\Temp\opencode\macrovix-phase00-normalized-attachment-batch-01`. No document was created, no artwork was touched, no VBA/GMS was invoked and Phase 1 did not begin.

**Gate:** 3/3 independent read-only attachments passed all applicable checks. The batch authorization is exhausted; Phase 0 remains open for separately authorized disposable rectangle and known-source VBA tests and remaining capability evidence.

## 2026-11-28 — Disposable artwork feasibility

### SDK, signatures and source

Verified member presence with `tools/compatibility-runner/Get-TypeLibraryEvidence.ps1 -MemberTypes ...` on the installed x64 `VGCoreAuto.tlb` (23.5, `REGKIND_NONE`). Signatures and argument order were checked in the locally installed `Corel.Interop.VGCore.dll`. The SDK web pages were unavailable to the probe; the installed library supplies the cited help strings.

| Installed interface | Signature or property family | Evidence on this run |
|---|---|---|
| `IVGApplication` | `Document CreateDocument()`; `Documents Documents { get; }`; `double ConvertUnits(double Value, cdrUnit FromUnit, cdrUnit ToUnit)` | Create and inventory verified live; conversion signature/help extracted only. |
| `IVGDocument` | `Pages Pages { get; }`; `string FilePath { get; }`; `string Name { get; set; }`; `cdrUnit Unit { get; set; }`; `double DrawingOriginX/Y { get; set; }`; `cdrReferencePoint ReferencePoint { get; set; }`; `bool Dirty { get; set; }`; `void Close()` | Unsaved ownership, page access, `Dirty` and `Close` exercised. Name/units/origin were not reached. Type-library help says `Name` is the VBA object name and the default drawing origin is at the lower-left corner. |
| `IVGPage` | `Layers Layers { get; }`; `Shapes Shapes { get; }`; `double LeftX/BottomY/RightX/TopY { get; }`; `double SizeWidth/SizeHeight { get; set; }` | Layer collection verified; bounds and shape collection not reached. Help describes edge coordinates and the lower-left page anchor. |
| `IVGLayer` | `bool Master/Editable { get; set; }`; `bool IsSpecialLayer { get; }`; `Page Page { get; }`; `Shapes Shapes { get; }`; `Shape CreateRectangle(double Left, double Top, double Right, double Bottom, int CornerUL = 0, int CornerUR = 0, int CornerLR = 0, int CornerLL = 0)` | Layer flags and `Page` read live; the ancestry check rejected unequal COM identities. Rectangle dispatch and shape enumeration not reached. Help describes `Page` as the page on which the layer resides. |
| `IVGShape` | `int StaticID { get; }`; `cdrShapeType Type { get; }`; `Layer Layer { get; }`; `Page Page { get; }`; `void GetBoundingBox(out double x, out double y, out double Width, out double Height, bool UseOutline = false)` | Extracted only. Help describes bounding-box position relative to the lower-left corner. The harness requests geometric bounds without outlines. |
| `IVGDocuments/Pages/Layers/Shapes` | `int Count { get; }`; indexed `Item` getter (`int` for documents/pages; `object` for layers/shapes) | Document/page/layer collection members exercised. Shape collection members extracted only. |
| `IVGApplication` / `IVGGMSManager` | `GMSManager GMSManager { get; }`; `GMSProjects Projects { get; }`; `object RunMacro(string ModuleName, string MacroName, ref object[] Parameters)` | Extracted only. The help string says “Runs a macro in a GMS module”; a VARIANT return type does not establish that it carries a VBA function's result. No macro project accessed or installed. |

The planned conversion uses the page's lower-left edge readback as the anchor, adds canonical millimeters converted with `1`, `25.4`, or `25.4/72` mm per native unit, and requests `Left, Top, Right, Bottom`. Readback uses the native geometric box and CorelDRAW `ConvertUnits` as an independent conversion oracle. **These coordinate and conversion behaviors were not experimentally verified.**

### Build and non-native tests

Build: `dotnet build tests/compatibility/ReadOnlyProbe.PolicyTests/ReadOnlyProbe.PolicyTests.csproj -warnaserror`, zero warnings/errors after correcting a C# test array's element type. **96 automated checks passed:** 37 existing schema fixtures, 5 existing non-attach infrastructure checks, 49 simulated policy checks (39 preserved plus 10 new), 2 new CLI/PowerShell smoke checks, and 3 offline VBA fixture/eligibility/expected-result checks. The simulated cases cover unit/coordinate round trips, individual edge tolerance, non-finite inputs, denied/stale/foreign/mismatched targets, all four outcomes, inspection after `UNKNOWN`, replay refusal, and successful mutation status surviving cleanup failure. No live transport fault or negative rectangle dispatch was exercised.

### Live results — Extended lab build 23.5.0.506

Procedure: [`Invoke-DisposableRectangleProbe.ps1`](../tests/compatibility/Invoke-DisposableRectangleProbe.ps1) with explicit activation and disposable-artwork switches, a newly identified PID, and new local evidence directory. The operator authorized at most five activations; **one** was used. The probe verified PID `28228` (creation `2026-11-28T00:13:40.7073024Z`), HWND `3412422` owned by the same process, x64 executable build and normalized application version both `23.5.0.506`, and the same CorelDRAW process before and after. `CoCreateInstance` returned `0x00000000` in **6.1928 ms**. The watchdog completed in **4641.2134 ms** (exit 1). No new CorelDRAW process was observed.

| Unit | Expected L/B/R/T (mm) | Actual / absolute errors | Operation |
|---|---|---|---|
| mm | 20 / 30 / 60 / 55 | Not measured | `NOT_DISPATCHED` (`Dispatched=false`, `Response=NONE`); failed at `TARGET_OWNERSHIP_MISMATCH` |
| in | 20 / 30 / 60 / 55 | Not measured | Skipped after the mm failure |
| pt | 20 / 30 / 60 / 55 | Not measured | Skipped after the mm failure |

- `Application.CreateDocument()` returned the only new item in the `Documents` collection and the probe confirmed it had no file path. Creation was independently recorded as `SUCCEEDED` in **2554.1415 ms**, correlation ID `ac3216e6-4256-4d32-8a4a-f2022dfafae1`. Document inventory **0 → 1 → 0**. Ownership for document cleanup was certain; ownership for layer mutation was not.
- The disposable had **one page and two layers**. Layer ordinal 2 met the non-master, non-special, editable predicates, but the `Page` from that layer and `Document.Pages[1]` did not compare equal by their COM `IUnknown` identity. That fails the guard; present evidence does not establish whether the underlying page differed or the API returned distinct proxies. No registry target was issued, document label and unit setting were not reached, and no shape was created or enumerated. Live denied/stale tests had not started; the overall rectangle request did not dispatch and no uncertain rectangle outcome exists.
- The probe verified the disposable inventory and unsaved file path again, cleared the dirty flag on that document only, closed it and confirmed exact restoration. **12/12** acquired COM scopes released, zero errors; COM uninitialized and STA joined normally. No user document was present or mutated.
- Raw local logs: `C:\Users\Ketan\AppData\Local\Temp\opencode\macrovix-phase00-disposable-artwork-01` (`mm-before.json`, `mm-after.json`, `mm-output.json`, `mm-watchdog.json`). The runner stopped and made no retries. Unused authorizations expired.

### VBA fixture and gate

The exact source is [`MacroVixPhase00.bas`](../tests/compatibility/fixtures/MacroVixPhase00.bas), SHA-256 **`8F45688ABEF101FFEFA0EEA07BFBE79FE839A2D71A021E53F9D4476550B0A524`** (pinned LF source). `MacroVixPhase00.MacroVixPhase00Probe` returns only the literal `MACROVIX_PHASE_00_OK`. No native fixture project was installed or inspected; **0 VBA invocations, no native HRESULT or result**, because the rectangle gate failed. See the [operator preparation and evidence requirements](PHASE_00_CHECKLIST.md#vba-fixture).

**Follow-up:** Request new authorization for a read-only identity diagnostic in a newly tracked disposable document. Corroborate the layer-derived and collection-derived pages with installed `Page.Index`, `Pages.Parent`, and native collection membership; do not accept an ordinal alone or relax targeting. Rectangle shape, coordinate, negative live and VBA qualification remain open.

## 2026-11-28 — Native object identity diagnostics

**Confirmed category D, on this disposable fixture and build:** distinct COM page objects represent a corroborated logical CorelDRAW page. The original `Layer 1` selector did not accidentally choose a master or special layer. The previous rectangle refusal remains valid and historical; no rectangle was dispatched in either diagnostic.

The original harness called `Marshal.GetIUnknownForObject`, released the temporary reference, and compared the returned canonical addresses during the same STA operation with both RCWs in scope. It did not compare managed addresses, `IDispatch`, or an arbitrary interface pointer. The new comparator holds both canonical `IUnknown` references during equality, balances both releases in `finally`, and keeps the objects alive. [Microsoft's `QueryInterface` rules](https://learn.microsoft.com/windows/win32/com/rules-for-implementing-queryinterface) distinguish canonical identity from arbitrary interface addresses. A test-only COM object exposing two interfaces confirmed unequal interface addresses can resolve to the same canonical `IUnknown`. Diagnostic `Ixx` labels are scoped to one STA walk; they are not raw addresses or durable object identifiers. Generation-scoped MacroVix handles remain opaque and separately validated.

### Installed API

Verified getters in x64 `VGCoreAuto.tlb` 23.5 and signatures in the installed interop assembly:

| Interface | Available and read in the diagnostics | Absent / limits |
|---|---|---|
| `IVGDocument`, `IVGPages` | `Document.Pages: Pages`, `Document.MasterPage: Page`, `Pages.Count: int`, `Pages.Item[int]: Page`, `Pages.Parent: Document` | Installed help documents `Pages[0]` as the master page; its COM identity differed from `Document.MasterPage`. |
| `IVGPage` | `Index: int`, `Name: string`, `Layers/AllLayers: Layers`, `ActiveLayer: Layer`, `Parent: Pages`, `SizeWidth/SizeHeight: double` | `Page.Document` absent. Follow `Page.Parent.Parent` to the document; `ActiveLayer` is diagnostic only. Installed help says `AllLayers` includes master layers. |
| `IVGLayer`, `IVGLayers`, `IVGShapes` | `Layer.Page: Page`, `Name: string`, `Index: int`, `MasterLayer: Layer`, `Master/IsSpecialLayer/IsGuidesLayer/IsGridLayer/IsDesktopLayer/Editable/Visible/Printable: bool`, `Layer.Parent: Layers`, `Layers.Parent: Page`, `Layer.Shapes: Shapes`, `Shapes.Count: int`, layer collection `Count` and `Item[object]` | `Layer.IsMasterLayer` absent; use `Master`, special flags, and independent membership. `MasterLayer` was the same layer for the local candidate and mapped master projections to master layers; its presence is not a master-layer predicate. No individual shape could be traversed (all counts zero). |

The supplied online Corel `Page.Layers` page did not return an article body. Installed help and the observed collections are the evidence.

### Page and layer matrix

Each disposable had one normal page (`Pages[1]`, index 1, `Page 1`) and one master page (index 0, `Master Page`). Page dimensions were 8.2677165354 × 11.6929133858 inches. Every reported page's `Page.Parent.Parent` matched the owned document (`I01` within each session). Both sessions captured 60 page paths, 59 comparisons against the selected page, 14 layer paths and no getter errors. Representative comparisons against `Pages[1]` (`I02`):

| Path | Canonical label | Index / logical classification | Same `IUnknown` | Same managed ref. | Same owning doc. | Collection corroboration |
|---|---|---|---|---|---|---|
| A. `Document.Pages[1]` | `I02` | 1 / normal | reference | reference | yes | Selected from normal collection position 1. |
| B. Repeat `Document.Pages[1]` | `I05` | 1 / normal, distinct COM object | no | no | yes | Same persisted document collection path; its layers independently matched the candidate in the corrected selector. |
| C. `normal.Layers[2].Page` | `I18` | 1 / normal, distinct COM object | no | no | yes | Its `Layers` contains the same canonical candidate exactly once. |
| C repeat. `normal.Layers[2].Page` again | `I19` | 1 / normal, distinct COM object | no | no | yes | The repeated getter itself did not return the same canonical pointer. |
| D. `master.Layers[1].Page` | `I46` | 0 / master path | no | no | yes | Source is the master Guides layer; it is excluded from the normal target. |
| E. `Document.MasterPage` | `I03` | 0 / master | no | no | yes | Candidate absent from this page's layers. |
| F. `Document.Pages[0]` | `I04` | 0 / documented master access | no | no | yes | Distinct object from `MasterPage`; metadata is descriptive, not authority. |
| F. `normal.Layers[2].Parent.Parent` | `I20` | 1 / normal, distinct COM object | no | no | yes | Alternative page chain contains the same canonical candidate exactly once. |

`normal.Layers` contained the local Guides layer (index 0, canonical `I06`, special) and `Layer 1` (position/index 2, canonical `I07`, non-master, non-special, editable, visible, printable). The same `I07` appeared at `normal.AllLayers[4]` and `normal.ActiveLayer`; selection did not rely on active state. `normal.AllLayers` also exposed master/special Guides, Desktop and Document Grid projections (`I08`–`I10`), distinct from their corresponding master layers (`I11`–`I13`). These projections could have `Layer.Page.Index = 1`, demonstrating why an index or page name alone cannot authorize a mutation. The master `Layers` and `AllLayers` both contained the corresponding master Guides, Desktop and Grid in that order. Guides/Desktop were editable and visible but not printable; Grid was neither editable, visible nor printable. All reported shape counts were zero.

The corrected selector accepts only a **unique** editable, non-master, non-special layer in a one-normal-page disposable. The selected page, a fresh `Document.Pages[1]`, `Layer.Page`, and `Layer.Parent.Parent` each must lead to the canonical owned document, report the same positive page index and contain the target canonical layer exactly once. The owned master page must report index 0 and contain no such layer. It revalidates the proof before any future dispatch. This is logical corroboration, not a declaration that unequal page pointers identify the same COM object, and is not qualified for arbitrary multi-page documents or other builds.

### Attempts, cleanup and checks

| Attempt | Purpose and result | Activation / total | Document inventory | References and STA |
|---|---|---:|---|---|
| 1 | Reproduced the historical selection and isolated unstable page COM identities. Exit 0. | `S_OK`, 6.8299 ms / 4181.903 ms | **0 → 1 → 0**, restored | 295/295 owned scopes; 863/863 catalog/comparison `IUnknown` references; normal STA shutdown |
| 2 | Fresh disposable revalidated the shared rectangle selector. It accepted `Layer 1`, ordinal 2; all four page claims matched and master membership was zero. The diagnostic then failed during document cleanup, exit 1. | `S_OK`, 4.6151 ms / 3899.2172 ms | **0 → 1 → unconfirmed** | 330/330 owned scopes; 864/864 catalog/comparison `IUnknown` references; normal STA shutdown |

Both attempts independently verified the existing PID `28228`, created `2026-11-28T00:13:40.7073024Z`, and HWND `3412422`; no new process appeared. The second cleanup returned `0x80010001` (`RPC_E_CALL_REJECTED`) and reported `FAILED_OR_UNCONFIRMED`. The available error does not distinguish the specific cleanup read, close or inventory verification call. Normal COM teardown is not proof of document closure. The probe stopped without retrying; the operator should inspect the second disposable and any modal state before further native work. Both activation authorizations were consumed. No artwork, VBA or GMS operations ran.

Reproduction (separate activation/disposable approval and fresh PID/timestamp required): `ReadOnlyProbe.exe identity $target.Id $target.StartedUtc --allow-local-server-activation --allow-disposable-identity`. Both runs used independent before/after process snapshots and a non-killing 30-second watchdog. Raw `before.json`, `after.json`, `output.json` and `watchdog.json` files are outside Git under `C:\Users\Ketan\AppData\Local\Temp\opencode\macrovix-phase00-native-identity-01` and `macrovix-phase00-native-identity-02`.

Build passed with zero warnings/errors. **105 automated checks passed**: 57 non-CorelDRAW policy/COM fixture checks, 37 schema fixtures, 5 infrastructure checks, 3 CLI/runner smoke checks and 3 offline VBA checks. This preserves all 96 prior checks. The native diagnostics are separate evidence. Phase 0 remains open; coordinate, rectangle, live negative/stale target, nonempty shape and VBA gates remain pending.

## 2026-11-28 — Cleanup recovery and COM resilience

**Recovery gate did not pass.** The historical second identity diagnostic logged `0x80010001` only for its multi-call cleanup block. Source/log review cannot determine whether it came from `Document.Close`, `Document.FilePath`/`Dirty`, `Documents.Count`/`Item`, or another cleanup call in the block. The HRESULT alone also does not identify the server's rejection type. No claim that the historical close call itself failed is justified.

### Live reconciliation

- Before activation, inspected the selected PID's top-level Windows windows read-only. The CorelDRAW main window was enabled and responding; no visible owned dialog or `#32770` dialog was observed. Three enabled hidden-class browser helper windows had no owner. This is a point-in-time window check; no independent operator modal confirmation was received.
- Ran `ReadOnlyProbe.exe reconcile $target.Id $target.StartedUtc --allow-local-server-activation --recovery-state $newProofPath`, with a fresh PID/UTC creation snapshot and non-killing 30-second watchdog. **One** additional live activation, `S_OK` (`0x00000000`) in **6.5694 ms**; total probe **425.0318 ms**, exit 0. The returned application belonged to PID **28228**, started `2026-11-28T00:13:40.7073024Z`, build `23.5.0.506`. No new CorelDRAW process was observed.
- `Application.Documents` / `Count` / `Item` / `Count` reported a stable count of **1**, compared with the historical baseline **0**. `CROSS_SESSION_OWNERSHIP_UNCERTAIN`; no recovery proof issued. The record does not establish that the open document is the second disposable. No durable ownership marker was captured in the earlier diagnostic; do not substitute names, unsaved state, empty artwork, an old COM pointer or stale handle.
- STA message filter installed/restored successfully; **zero rejection callbacks and retries** reported during these reads. Released **4/4** owned COM scopes with zero errors; COM uninitialized and STA joined. This verifies filter registration lifecycle and ordinary reads on the lab build, not a live retry on a rejected CorelDRAW call.
- Read-only attempt files: `C:\Users\Ketan\AppData\Local\Temp\opencode\macrovix-phase00-recovery-01`. No document close or mutation was called. No recovery-state file was generated. Operator reconciliation remains required.

### Implementation and checks

Consulted Microsoft's [RetryRejectedCall](https://learn.microsoft.com/windows/win32/api/objidl/nf-objidl-imessagefilter-retryrejectedcall), [SERVERCALL](https://learn.microsoft.com/windows/win32/api/objidl/ne-objidl-servercall), [MessagePending](https://learn.microsoft.com/windows/win32/api/objidl/nf-objidl-imessagefilter-messagepending), and [CoRegisterMessageFilter](https://learn.microsoft.com/windows/win32/api/objbase/nf-objbase-coregistermessagefilter) declarations. The filter uses 32-bit callback returns and ticks/reject kinds, pointer-sized thread handles and interface pointers, and restores the prior filter on its registering STA. All possible non-allowlisted callbacks fail closed. See [ADR-028](adr/ADR-028.md).

Added per-member timestamps, classification, duration, outcome and HRESULT for the scoped Corel calls; logged every retry decision. An unclassified path has no retry. Close records a separate returned/uncertain outcome, after-close inventory is a separate read phase, and COM release and STA exit remain separate. A scoped read can retry only for an actual `SERVERCALL_RETRYLATER`, with 200/500/1000 ms delays, count 3 and total window 3 s. `SERVERCALL_REJECTED`, mutations (including `CreateDocument`, `CreateRectangle` and document setters), activation, close and unclassified calls never retry. `Document.Close` is never replayed after uncertain results; the probe may inspect inventory read-only and still stops the batch on the failure.

The runner now requires a process-bound recovery file and refuses creation if the current zero-document baseline changed. The batch file records `NOT_CREATED`, `CREATED_AND_OWNED`, `READY`, `MUTATION_DISPATCHED`, `MUTATION_VERIFIED`, `CLOSE_REQUESTED`, `CLOSED_CONFIRMED`, `CLEANUP_UNCONFIRMED` or `OWNERSHIP_UNCERTAIN` and blocks new cases until confirmed shutdown. Lifecycle evidence aids operator recovery; it is not a durable document identity grant. The corrected selector remains restricted to the verified single-normal-page fixture.

Build `dotnet build tests/compatibility/ReadOnlyProbe.PolicyTests/ReadOnlyProbe.PolicyTests.csproj -warnaserror`: **zero warnings/errors**. **120 checks passed**: 71 policy/COM fixture checks, 37 contract fixtures, 5 infrastructure checks, 4 CLI/runner smoke checks, and 3 offline VBA checks. Preserved the prior 105. Actual Windows STA registration/restoration used a fixture filter; rejection decisions, unknown outcomes and recovery blocking were simulated. No CorelDRAW modal rejection was induced.

### Rectangle and VBA gates

| Unit | Expected canonical L/B/R/T | Native arguments, measured bounds and errors | Result |
|---|---|---|---|
| mm | 20 / 30 / 60 / 55 mm | Not collected | Not run — recovery gate closed |
| in | 20 / 30 / 60 / 55 mm | Not collected | Not run — recovery gate closed |
| pt | 20 / 30 / 60 / 55 mm | Not collected | Not run — recovery gate closed |

No new disposable was created, so no live denied/stale test or document cleanup operation ran. No VBA/GMS was invoked. Unused activation authorizations expired. After manual reconciliation, separately authorize a fresh zero-inventory read and the three sequential rectangle cases. Only after that gate, separately authorize manual known-source lab fixture preparation and confirm `RunMacro` binding and actual return semantics before considering one VBA invocation. The [fixture procedure](PHASE_00_CHECKLIST.md#vba-fixture) is unchanged.

## 2026-11-28 — Welcome Screen recovery and corrected rectangle validation

The operator reported the Welcome Screen with no drawing tabs or modal dialogs and authorized a new batch. Fresh preflight selected the only running CorelDRAW process: PID **18968**, created `2026-11-28T03:58:49.2803842Z`, HWND **3018792**, registered x64 executable and application build **23.5.0.506**. The process matched the probe's Windows session, user, elevation and integrity. It was not the historical process from the cleanup failure.

The read-only `reconcile` command returned **0** open documents against the recorded **0** baseline, `BASELINE_RESTORED`. It issued a new process-bound recovery record (`Reconciled=true`, `Lifecycle=NOT_CREATED`). No historical document was closed by the probe. The reconciliation activation returned `S_OK` in **7.3208 ms**; total probe **409.8465 ms**, 3/3 COM scopes released, normal STA exit, no callback or retry. This resolves the inventory gate, not which historical cleanup member raised `0x80010001`.

Ran the [existing rectangle procedure](PHASE_00_CHECKLIST.md#rectangle-protocol) once, in mm → in → pt order, with the new recovery record. **Four** local-server COM activations total, one reconciliation and three rectangle sessions. All returned `S_OK`. Fresh before/after process snapshots and HWND checks kept every operation on PID 18968; no new CorelDRAW process was observed.

| Case | Native `CreateRectangle` arguments, L / T / R / B | Native `GetBoundingBox` converted to edges L / B / R / T (outline excluded) | Canonical measured edges L / B / R / T (mm) | Absolute edge errors L / B / R / T (mm) |
|---|---|---|---|---|
| mm | 20 / 55 / 60 / 30 | 20 / 30 / 60 / 55 | 20 / 30 / 60 / 55 | 0 / 0 / 0 / 0 |
| in | 0.7874015748031497 / 2.1653543307086616 / 2.362204724409449 / 1.1811023622047245 | 0.7874015748031497 / 1.1811023622047243 / 2.362204724409449 / 2.165354330708661 | 20 / 30 / 60.000000000000014 / 54.999999999999986 | 0 / 0 / 1.4210854715202004e-14 / 1.4210854715202004e-14 |
| pt | 56.69291338582678 / 155.90551181102364 / 170.07874015748033 / 85.03937007874016 | 56.69291338582677 / 85.03937007874016 / 170.0787401574803 / 155.90551181102364 | 20 / 30 / 60 / 55.000000000000014 | 0 / 0 / 0 / 1.4210854715202004e-14 |

All cases used zero corner radii and verified width and height of **40 × 25 mm** to floating-point precision. CorelDRAW's `ConvertUnits` independently converted the native measurements to canonical mm. Page edge readback anchored the fixture at native `(0,0)` in each case, despite nonzero reported `DrawingOriginX/Y` and the `cdrTopLeft` reference point. This verifies the observed layout and fixture, not arbitrary shifted page anchors, reference points, multi-page documents or other builds.

Each document had one normal page and one verified eligible layer (ordinal 2). The owned document, four independent page paths, canonical layer membership exactly once and absence from the master all passed. The harness advanced generation 1 to 2 and retired real registry entries backed by the live document/page/layer. In each case **10 negative requests** returned `NOT_DISPATCHED` before native dispatch and left identical empty inventories. The coverage included missing consent, stale generation, retired document/page/layer handles, invalid geometry and non-finite coordinates. The non-owner and wrong-parent requests were synthetic handle/registry challenges exercised inside the live fixture; they did not target another live user document. Audit confirmed **30 rejected requests and zero unintended shapes**. Exactly one authorized `Layer.CreateRectangle` call per case produced shape ID `4` in both the target layer and page inventory; the IDs are document-local.

| Unit | Activation / rectangle / close / total probe (ms) | Document inventory | COM/STA cleanup |
|---|---|---|---|
| mm | 5.1822 / 25.2999 / 1265.2387 / 4182.7352 | 0 → 1 → 0 | 87/87 scopes, normal STA |
| in | 4.9993 / 11.6951 / 1272.0605 / 3409.1671 | 0 → 1 → 0 | 87/87 scopes, normal STA |
| pt | 5.3261 / 14.6529 / 1277.4115 / 3465.2248 | 0 → 1 → 0 | 87/87 scopes, normal STA |

All three rectangle operations were `SUCCEEDED`, with `Document.Close` returning once per disposable and subsequent inventory verification confirming `CLOSED_CONFIRMED`. No native call failures, rejection callbacks, retries, cleanup errors or unknown outcomes were observed. Filter registration/restoration succeeded in all sessions. The final recovery record is `CLOSED_CONFIRMED`, `InventoryCount=0`, `Reconciled=true` on PID 18968. The last before/after process comparison and zero inventory were observed within this batch; no additional verification activation was used.

Preflight build succeeded with **0 warnings and 0 errors**. All **120 automated checks passed**: 71 policy/COM fixture checks, 37 contract fixtures, 5 infrastructure checks, 4 CLI/runner smoke checks and 3 offline VBA checks. An independent log audit checked rejection codes, inventory equality, native call counts and teardown. No implementation or test sources changed for this batch. Raw evidence and initial/final recovery records are outside Git in `C:\Users\Ketan\AppData\Local\Temp\opencode\macrovix-phase00-welcome-recovery-01` and its `rectangle-batch` subdirectory.

**Result:** the recovery and three-case rectangle gates passed on the Extended-tier CorelDRAW 2021.5 lab installation. No VBA or GMS operations occurred; there is still no Primary-tier evidence. Phase 0 remains open.

## 2026-11-28 — Native VBA API and read-only GMS discovery

The operator accepted the three independent read-only attachments and all single-normal-page disposable milestones: native document lifecycle; explicit document/page/layer targeting and corroborated ownership; mm/in/pt rectangle creation and canonical conversion; bounds within 0.01 mm; 30 denied, stale or invalid requests with zero unintended mutations; and confirmed closure, COM release and STA shutdown. Historical failures remain above.

Verified every byte of [`MacroVixPhase00.bas`](../tests/compatibility/fixtures/MacroVixPhase00.bas). SHA-256: `8F45688ABEF101FFEFA0EEA07BFBE79FE839A2D71A021E53F9D4476550B0A524`. The module consists of its `VB_Name` attribute, `Option Explicit`, one public zero-argument `As String` function assigning `MACROVIX_PHASE_00_OK` to its own result, and trailing whitespace. It has no artwork, document, filesystem, network, registry or process operations.

**Installed type library and interop.** `Programs64\TypeLibs\VGCoreAuto.tlb`, VGCore `95e23c91-bc5a-49f3-8cd1-1fc515597048`, version 23.5, `SYS_WIN64`, SHA-256 `B88F272EF6A831537FD6ABC52017E47A5F08D1CB33E9F3F9DCD26C32CDEB9DE1`. Read the file with `LoadTypeLibEx(REGKIND_NONE)` and inspected the installed `Corel.Interop.VGCore.dll` projection.

| Members | Installed projection and qualification |
|---|---|
| `IVGApplication.GMSManager`, `VBE`, `InitializeVBA()` | Getters return `GMSManager` and `object` respectively; `InitializeVBA()` returns `bool`. Only `GMSManager` was exercised. |
| `IVGGMSManager.Projects`, `GMSPath`, `UserGMSPath` | `GMSProjects` collection and two `string` directory getters. The three getters and `Projects.Count` returned live. |
| `IVGGMSProjects.Count`, `Item[object]` | `int` count and `GMSProject` by index or name. The harness enumerates by ordinal to detect collisions. No live item was available. |
| `IVGGMSProject.Name`, `DisplayName`, `FileName`, `FilePath`, `FullFileName`, `Dirty`, `Locked`, `PasswordProtected`, `Macros` | String identity/path fields, boolean state flags and `GMSMacros` procedure collection. No separate VBA module collection was found on this GMS project interface. The gate requires a module-qualified `GMSMacro.Name` and independently reviewed native-editor export; the collection's behavior for this function is unverified. |
| `IVGGMSMacros.Count`, `Item[object]`; `IVGGMSMacro.Name`, `Run()` | `int`, `GMSMacro`, `string`, and `void` respectively. The void `Run()` method cannot capture a function result; the probe does not use it. |
| `IVGGMSManager.RunMacro` | DISPID `1610743809`: returns `VT_VARIANT`; `ModuleName` and `MacroName` are input `VT_BSTR`; `Parameters` is an in/out pointer to a `SAFEARRAY(VARIANT)` and the type-library parameter count marks it as variadic. Installed .NET projection: `object RunMacro(string ModuleName, string MacroName, ref object[] Parameters)`. |

**Vendor evidence and limits.** The [2021 RunMacro reference](https://community.coreldraw.com/sdk/api/draw/23/m/gmsmanager.runmacro) describes calling a function or subroutine and exposes a Variant return. It does not establish what this function returns across the automation boundary. No installed macro was invoked to infer conventions. The proposed call uses `"MacroVixPhase00Lab"`, `"MacroVixPhase00.MacroVixPhase00Probe"` and a zero-element argument array by reference, subject to confirming the exact loaded metadata and documented binding. The interop call can provide a managed value or throw an exception; the harness captures the mapped type and bounded representation, duration and any exception HRESULT. An ordinary managed return is recorded as returned without claiming a raw VARIANT tag or success HRESULT. Exact native error behavior for this fixture is untested.

**Live GMS discovery.** Used **1 of 3** additional authorized local-server activations for `vba-discover`. The already-running, selected x64 CorelDRAW process matched PID **18968**, start `2026-11-28T03:58:49.2803842Z`, HWND **3018792**, normalized version **23.5.0.506**, and the registered executable and caller session/token checks. The census showed the same process afterward. Activation returned `0x00000000` in **8.3992 ms**; watchdog recorded **462.81 ms** total and exit **0**. The document inventory was **0 → 0**, `GMSManager.Projects.Count` was **0**, and neither returned standard GMS directory contained `MacroVixPhase00Lab.gms`. This is an empty loaded inventory at the time of inspection, not a claim that all disk locations are empty or VBA is unavailable. Invocation was `NOT_DISPATCHED`. All **5/5** owned scopes were released; filter installed and restored, no retry decisions or failed native calls, normal STA shutdown. Raw logs: `C:\Users\Ketan\AppData\Local\Temp\opencode\macrovix-phase00-vba-discovery-01`.

**Offline verification after the final runner edits.** `dotnet build tests/compatibility/ReadOnlyProbe.PolicyTests/ReadOnlyProbe.PolicyTests.csproj -warnaserror` succeeded with zero warnings/errors. Preserved all **120** prior checks and added **15**: 85 policy/COM/VBA fixture checks, 37 contract fixtures, 5 infrastructure checks, 5 CLI/runner checks (including script parse), and 3 offline VBA checks. Return values and invocation errors in the automated tests were simulated. Native rectangle evidence was carried forward; neither rectangle cases nor native VBA invocation were rerun here.

**Gate open for operator preparation only.** Use the [manual fixture steps](PHASE_00_CHECKLIST.md#vba-fixture). No GMS project was created or changed by the probe. Matching loaded project and procedure metadata, source attestation, exact binding and actual result transport remain pending. No retry is authorized after a dispatch; a missing or different value fails the evidence gate. A host-editor observation would require separate approval and cannot qualify COM result transport. Phase 0 remains open.

## 2026-11-28 — Prepared VBA fixture: project found, procedure gate blocked

The operator reported preparing `MacroVixPhase00Lab` in the VBA editor and authorized up to three additional local-server activations and one gated invocation. The probe did not install or edit any project.

| File | SHA-256 |
|---|---|
| `C:\Users\Ketan\AppData\Roaming\Corel\CorelDRAW Graphics Suite 2021\Draw\GMS\MacroVixPhase00Lab.gms` | `4389C8EB35B87A2CABFEC41FD155EBB340F3502CD17032BD219FF81B5A10A14B` |
| `D:\ketan\github\macrovix\MacroVixPhase00.exported.bas` | `B651CA14CBC8CD0D31A30015A6A290932308AA9F8FF378A7897E8894AD8A3CF6` |
| `tests/compatibility/fixtures/MacroVixPhase00.bas` | `8F45688ABEF101FFEFA0EEA07BFBE79FE839A2D71A021E53F9D4476550B0A524` |

The pinned hash matched. Both source files were decoded as strict UTF-8 and compared ordinally after converting only the export's six CRLF line endings to LF (173 versus 167 bytes). The exported module contains precisely the approved zero-argument `MacroVixPhase00.MacroVixPhase00Probe` string function and no additional executable code. A single matching export does not establish the contents of the entire loaded project.

The build passed with zero warnings and errors; all **135** existing checks passed (85 policy/COM, 37 contract, 5 infrastructure, 5 CLI/runner, 3 offline VBA). One read-only `vba-discover` activation ran on verified CorelDRAW PID **27924**, start `2026-11-28T12:37:59.3492873Z`, HWND **3542984**, registered x64 executable, matching caller identity and normalized build **23.5.0.506**. `CoCreateInstance` returned `S_OK` in **7.1635 ms**; the watchdog completed in **568.0495 ms**, exit 0. Snapshots showed the same process before and after, and document inventory stayed **0 → 0**. Among 11 loaded projects, exactly one candidate had the expected `Name`, `FullFileName` and clean, unlocked, unprotected status. The GMS hash was unchanged after discovery.

The loaded project's `Macros` getter returned normally, but repeated `GMSMacros.Count` reads yielded no enumerable entries (no `GMSMacros.Item` calls). The collection supplied no exact procedure binding and cannot prove the project has no other executable code. The absence of an entry does not establish that the function is missing from the editor or cannot run. The procedure gate therefore remained closed. The latest persisted recovery record is `CLOSED_CONFIRMED` with zero inventory for PID 18968; it cannot authorize PID 27924. No new recovery record was issued after discovery failed to establish procedure identity.

**Native invocation: `NOT_DISPATCHED`.** There is no VBA return value, return type, invocation duration or invocation HRESULT. All **17/17** owned COM scopes were released, the prior filter was restored, STA shutdown was normal, and no callback, retry, or failed native member was recorded. Evidence: `C:\Users\Ketan\AppData\Local\Temp\opencode\macrovix-phase00-vba-prepared-01`. One activation was used in this authorization; no second discovery or reconciliation was attempted.

Operator verification of the entire lab project in Project Explorer is required. The current COM route remains blocked unless exact procedure identity can be established by approved evidence accepted by the runner. Any host-editor sentinel observation requires separate approval and would not qualify COM result transport.

## 2026-11-28 — Source-verified laboratory VBA invocation passed

The operator reported that two VBA editor screenshots showed the dedicated project, its sole visible executable module `MacroVixPhase00`, the public zero-argument `String` function `MacroVixPhase00Probe`, its sentinel assignment and an empty `ThisMacroStorage`. This was operator attestation of the inspected project; the probe did not automate the editor or independently audit the screenshots. Automated checks separately verified all three approved file digests in the preceding table and an exact source match after CRLF-to-LF conversion only. Before/after disk audit found all three hashes unchanged; the invocation also hashed the read-locked GMS immediately before and after the call.

Corel's [2021 `RunMacro` reference](https://community.coreldraw.com/sdk/api/draw/23/m/gmsmanager.runmacro) describes invoking functions and subroutines. The current endpoint returned no usable body on re-fetch; the prior review and installed VGCore 23.5 type-library evidence establish the API surface. The installed interop was rechecked: `object RunMacro(string ModuleName, string MacroName, ref object[] Parameters)`, projected from the `VARIANT`, two `BSTR` inputs and an in/out `SAFEARRAY(VARIANT)` by reference. No evidence establishes that `GMSProject.Macros` excludes all VBA functions. For this fixture specifically, the collection again reported **0** entries while the fixed direct binding succeeded. The source-derived names and exact byte digests, operator review and strict native project identity authorized the one-shot binding; enumeration did not supply the procedure.

**Preflight:** Build with `-warnaserror` passed with zero warnings/errors. All **139** checks passed: 89 policy/COM (including four new restricted-binding checks), 37 contract, 5 infrastructure, 5 CLI/runner and 3 offline VBA. The first authorized activation reconciled the existing verified CorelDRAW x64 process, PID **27924**, start `2026-11-28T12:37:59.3492873Z`, HWND **3542984**, normalized build **23.5.0.506**. The prior clean record belonged to a different process and was retained. The fresh process-bound record confirmed **0** documents, `BASELINE_RESTORED`, `Reconciled=true`, `Lifecycle=NOT_CREATED`. Activation was `S_OK` in **7.2275 ms**; total **467.1266 ms**, **3/3** owned scopes released, filter restored, STA shutdown normal.

**Invocation:** The second activation returned `S_OK` in **5.4306 ms** and verified the same process/build. Native metadata twice confirmed one exact clean, unlocked, unprotected lab project among 11 loaded projects at the approved path. The probe observed an empty native macro collection and recorded `OPERATOR_REVIEWED_PINNED_SOURCE`. It dispatched exactly one `GMSManager.RunMacro("MacroVixPhase00Lab", "MacroVixPhase00.MacroVixPhase00Probe", ref arguments)` with an empty `object[]`. Dispatch ID `710d2e14-783e-4821-9f67-44cbb94e519d` was persisted before the call. Native interop returned **`System.String`**, exact value **`MACROVIX_PHASE_00_OK`**, in **3.5029 ms** (probe operation **3.6016 ms**), `RETURNED` and `SUCCEEDED`. No exception occurred. Successful-call raw HRESULT and VARIANT tag are not exposed by this interop projection; the activation HRESULT is separate. No other binding was tried.

**Postflight:** Documents stayed **0 → 0**. The GMS digest `4389C8EB35B87A2CABFEC41FD155EBB340F3502CD17032BD219FF81B5A10A14B` matched before and after. All **30/30** owned scopes released, the prior filter was restored, no retry occurred, STA shutdown was normal, and the process census was unchanged. Probe exit 0, total **517.9761 ms**. The final recovery record is reconciled with `VbaInvocationAttempted=true`, `OperationOutcome=SUCCEEDED` and zero documents; it cannot be used for a replay. Used **two of three** activations and the single invocation authorized for this batch. Raw evidence: `C:\Users\Ketan\AppData\Local\Temp\opencode\macrovix-phase00-vba-binding-01`.

**Gate complete:** Known-source native VBA invocation and COM string return transport passed for this exact Extended-tier lab installation and fixture. General procedure discovery and production macro execution remain unqualified. Phase 0 remains open.

## 2026-11-28 — Advanced native capability investigation

The operator accepted COM connectivity, dedicated STA and process identity, single-page ownership and disposable lifecycle, rectangles in mm/in/pt and denied/stale safety, one native known-source VBA execution and exact String transport, reference cleanup and recovery on **CorelDRAW 2021.5 x64 23.5.0.506**. Prior error and recovery records are retained.

Offline extraction used `tools/compatibility-runner/Get-TypeLibraryEvidence.ps1` and `LoadTypeLibEx(REGKIND_NONE)` for the installed VGCore, CorelDRAW, CrlFrmWkOM, VBIDE and MSForms metadata, with managed signatures checked against the installed Corel interop. Inspected only shipped extension metadata and module inventory. Found the shipped plugin lifecycle/command and event signatures; no published exact-build custom docker deployment contract or supported recorder/debugger control API was established in the inspected sources. The [classified inventory](PHASE_00_ADVANCED_CAPABILITIES.md) records exact members, evidence classes, vendor sources, limitations and release implications.

Added `vbe-discover`: existing consent/process identity/STA/cleanup plus empty drawing inventory, exact unprotected clean lab project path and pinned GMS digest. It requests the available VBE object (classified unclassified/no-retry), named VBIDE project and only then, with matching identity, bounded component and known-procedure metadata. It does not initialize VBA, expose source text, access designers, inspect unrelated project source, change settings, subscribe to events, or invoke any macro. Before activation the selected process already had VBE7 loaded; the prior clean recovery record was read and was not modified.

| Activation | Native observation | Cleanup |
|---|---|---|
| 1 | `Application.VBE`, `VBE.Version=7.01`, and `VBE.VBProjects` returned. The first client sent `VBProjects.Item` as a property get and got `DISP_E_MEMBERNOTFOUND` (`0x80020003`). Installed VBIDE `FUNCDESC` shows `Item` is `INVOKE_FUNC`; corrected the client, not the host. | `S_OK` activation in 6.0991 ms; 521.9461 ms total; exit 1; 19/19 scopes |
| 2 | Correct method dispatch and named lookup returned. `Name`, `FileName`, `Protection`, `Saved` all returned; the project identity gate stopped before components. | `S_OK` activation in 6.8815 ms; 418.2711 ms total; exit 1; 20/20 scopes |
| 3 | Added non-sensitive evidence to identify the failing predicate. Name matched, filename present but not equal to the GMS manager path, protection `0`, saved `true`. `VBE_PROJECT_UNVERIFIED`; the identity rule was unchanged. No component or code reads. | `S_OK` activation in 5.6181 ms; 449.7883 ms total; exit 1; 20/20 scopes |

All three sessions independently verified PID **27924**, start `2026-11-28T12:37:59.3492873Z`, HWND **3542984**, x64 and build **23.5.0.506**, with unchanged process census, zero drawings before/after, stable lab GMS SHA-256 `4389C8EB35B87A2CABFEC41FD155EBB340F3502CD17032BD219FF81B5A10A14B`, normal STA teardown, restored filter and zero automatic retries. Each GMS read saw 11 projects, the exact lab candidate and zero native lab macro entries. `RunMacro` remained `NOT_DISPATCHED` in every session. The `FileName` mismatch does not prove a security restriction or a particular path alias. Evidence: `C:\Users\Ketan\AppData\Local\Temp\opencode\macrovix-phase00-advanced-01`, `-02`, and `-03` (individual directories with the same prefix).

Final `dotnet build tests/compatibility/ReadOnlyProbe.PolicyTests/ReadOnlyProbe.PolicyTests.csproj -warnaserror` passed, zero warnings/errors. **141 checks passed**: 90 policy/COM, 37 contract, 5 infrastructure, 6 CLI/runner and 3 offline VBA. All 139 existing checks were retained; added saved/unprotected exact-project policy and no-authorization-before-activation CLI checks. No native form, recorder, debugger, extension lifecycle, GMS writes or multipage mutation tests were authorized or performed. No Primary-tier installation was observed. At this review, exit was held pending fallback and support-baseline decisions.

## 2026-11-29 — Feasibility baseline and fallback approval

The reviewer accepted the documented 23.5.0.506 lab results and approved the [initial fallback approaches](PHASE_00_EXIT_REVIEW.md#approved-initial-approaches). This records approval of the evidence and implementation direction within the stated scope. Live retry, Primary-tier compatibility, general multipage mutation and direct VBIDE source access remain unqualified. Rebuilt with `-warnaserror` (zero warnings/errors) and reran all **141** existing checks without live CorelDRAW activation. Primary scope and transition were open at this point.

### Final approval and transition

The continuation approved the Extended-tier 23.5.0.506 installation as the initial native integration baseline and moved Primary-tier qualification to future compatibility/release gates. The [exit criteria review](PHASE_00_EXIT_REVIEW.md) found no remaining mandatory Phase 0 blocker. **Phase 0 COMPLETE — GO FOR PHASE 1; Phase 1 PLANNING.** All 141 checks passed again with zero warnings/errors. No live activation or GMS operation was performed. See [ADR-031](adr/ADR-031.md).
