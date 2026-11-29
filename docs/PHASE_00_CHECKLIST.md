# Phase 0 checklist

**COMPLETE — GO FOR PHASE 1** on 2026-11-29. See [final approval](adr/ADR-031.md).

- [x] Review bundle and audit Windows environment.
- [x] Record conditional approval, laboratory target and architecture decisions.
- [x] Check for Git metadata and add `.gitignore`; identify the supported Windows x64 .NET SDK.
- [x] Correct Phase 0 contracts, specifications and ADRs; run positive and negative schema fixtures.
- [x] Record registry and executable evidence without launching CorelDRAW; extract installed typelib version, architecture and type names.
- [x] Confirm canonical Git location and initialize the repository.
- [x] Verify and install .NET SDK 10.0.404 x64; pin it and build/run the minimal C# probe.
- [x] Verify standalone COM STA message dispatch and reject an unrelated PID before active-object lookup.
- [x] Add no-bind ROT census, process/token diagnostics, installed getter extraction and exact COM error reporting.
- [x] Build the separately gated activation strategy and run simulated policy and lifetime tests; do not invoke it live.
- [x] Refresh a running lab process and carry out the authorized bounded ROT retry. Confirmed matching PID 28228; one call returned `MK_E_UNAVAILABLE`.
- [x] Perform the one authorized local-server activation. COM returned `S_OK`; the returned window belonged to the selected process, and no new CorelDRAW process was observed. The probe then failed closed on the prefixed display version.
- [x] Correct and test strict build validation for the observed display version; report reference cleanup and STA shutdown on both outcomes.
- [x] Complete three independent end-to-end read-only attachments with verified process/build, application metadata, document enumeration and cleanup. Three passed. All document collections were empty; page/layer traversal was not applicable.
- [x] Verify native page and layer collection traversal on an authorized disposable document (one page, two layers observed).
- [x] Add guarded disposable rectangle harness and known-source VBA source fixture; verify installed signatures and run automated policy tests.
- [x] Diagnose the historical COM identity mismatch and verify the independent ownership rule on a fresh one-page disposable (read-only).
- [x] Implement and test STA-scoped retries, per-call cleanup evidence and the persistent rectangle gate.
- [x] Attempt read-only inventory reconciliation: one document observed against baseline zero; filter lifecycle and reference cleanup verified.
- [x] Reconcile the ambiguous-document inventory and modal state: operator confirmed the Welcome Screen without tabs or prompts; fresh COM inventory verified zero and issued recovery evidence.
- [x] Run three native rectangle variants and verify geometry, denied/stale handle dispatch refusal and cleanup. All passed; uncertain-outcome reconciliation remains covered by automated fixtures, with no live uncertain outcome in this batch.
- [x] Accept the lab rectangle milestones: explicit document/page/layer targeting and logical ownership, canonical conversion with 0.01 mm tolerance, 30 rejected requests and zero unintended mutations, disposable lifecycle and normal COM/STA shutdown.
- [x] Verify pinned VBA source, native GMS signatures, offline dispatch policy and read-only loaded-project discovery.
- [x] Prepare `MacroVixPhase00Lab.gms`, find the exact loaded project and match the exported source to the pinned fixture.
- [x] Verify the lab project's executable contents by operator inspection and establish the exact source-verified binding. Live `GMSMacros` enumeration returned no entries.
- [x] Verify one authorized VBA fixture. Native `RunMacro` returned the exact string sentinel; inventories and file hashes were unchanged, with normal COM/STA teardown.
- [x] Accept native COM connectivity, dedicated STA execution, process identity, controlled single-page ownership, disposable lifecycle, mm/in/pt rectangles, denied/stale mutation safety, native known-source VBA and String return transport, COM release and recovery for 23.5.0.506.
- [x] Record the [advanced capability findings](PHASE_00_ADVANCED_CAPABILITIES.md), [multipage and Primary test protocols](PHASE_00_EXIT_REVIEW.md), and proposed fallback decisions.
- [x] Approve the [initial fallback approaches](PHASE_00_EXIT_REVIEW.md#approved-initial-approaches) and retain the single-normal-page guard.
- [x] Approve 23.5.0.506 as the initial development baseline; defer licensed Primary-tier qualification to compatibility and release gates.
- [x] Record feasibility and compatibility evidence and the final exit approval in the repository. Move Phase 1 to planning.

## Rectangle protocol

Measure geometric bounds without stroke inflation (`Shape.GetBoundingBox(..., false)`). Canonical fixture: x=20 mm, y=30 mm, width=40 mm, height=25 mm. Each of three fresh authorized disposables must gain exactly one shape on the verified target, with each of the four edges within **0.01 mm absolute**. Creation converts the canonical values with the stipulated constants; readback uses the separate CorelDRAW `Application.ConvertUnits` path.

| Document unit | Millimeters per native unit | Expected left / bottom / right / top in mm |
|---|---:|---|
| mm | 1 | 20 / 30 / 60 / 55 |
| in | 25.4 | 20 / 30 / 60 / 55 |
| pt | 25.4 ÷ 72 | 20 / 30 / 60 / 55 |

Record both requested and native units, page origin/reference point, pre/post shape counts, and each measured result. Include a non-default origin or reference point on a disposable fixture to check translation if supported. For each denial or stale-generation request, record zero dispatched native mutations and unchanged fixture counts. If a sent request has an unconfirmed result, reconcile by inspection, record `UNKNOWN` until resolved, and do not automatically retry.

The [Welcome Screen batch](PHASE_00_EVIDENCE.md#2026-11-28--welcome-screen-recovery-and-corrected-rectangle-validation) verified zero documents and passed all three cases. For a future authorized rerun, require a fresh, process-bound zero-inventory proof, then use the corrected selector: verify an owned disposable with exactly one normal page and a unique eligible layer; require the canonical document and that layer's unique membership on all four page paths, with no matching layer on the master. Preserve generation and explicit target checks. The runner uses the fresh process PID, runs mm/in/pt sequentially and stops at the first ownership, geometry, watchdog or cleanup failure.

```powershell
$dotnet = 'C:\Program Files\dotnet\dotnet.exe'
& $dotnet build tests/compatibility/ReadOnlyProbe.PolicyTests/ReadOnlyProbe.PolicyTests.csproj -warnaserror
if ($LASTEXITCODE) { throw 'Build failed' }
& ./tests/compatibility/ReadOnlyProbe.PolicyTests/bin/Debug/net10.0-windows/ReadOnlyProbe.PolicyTests.exe
if ($LASTEXITCODE) { throw 'Policy tests failed' }
$probe = './tools/compatibility-runner/ReadOnlyProbe/bin/Debug/net10.0-windows/ReadOnlyProbe.exe'
& ./tests/compatibility/Test-ReadOnlyProbe.ps1 -ProbePath $probe
pwsh -NoProfile -File tests/contract/Test-Phase00Contracts.ps1
if ($LASTEXITCODE) { throw 'Contract tests failed' }
& ./tests/compatibility/Test-Phase00VbaFixture.ps1
$snapshot = (& $probe snapshot | Out-String | ConvertFrom-Json -DateKind String)
$snapshot.Result.CorelDraw
# Set $selectedLabPid from the fresh snapshot; choose new local evidence paths.
$target = $snapshot.Result.CorelDraw | Where-Object Id -eq $selectedLabPid
if (-not $target) { throw 'Select the already-running lab process' }
& $probe reconcile $target.Id $target.StartedUtc --allow-local-server-activation --recovery-state $newRecoveryStatePath
if ($LASTEXITCODE -or -not (Test-Path -LiteralPath $newRecoveryStatePath)) { throw 'Recovery gate closed' }
& ./tests/compatibility/Invoke-DisposableRectangleProbe.ps1 -ProbePath $probe `
    -CorelProcessId $selectedLabPid -EvidenceDirectory $newEvidencePath -RecoveryStatePath $newRecoveryStatePath `
    -AllowLocalServerActivation -AllowDisposableArtwork
```

## VBA fixture

The hashed source file is [`MacroVixPhase00.bas`](../tests/compatibility/fixtures/MacroVixPhase00.bas), SHA-256 `8F45688ABEF101FFEFA0EEA07BFBE79FE839A2D71A021E53F9D4476550B0A524`. The `.bas` also contains the VBA import metadata `Attribute VB_Name = "MacroVixPhase00"`. Its executable source is:

```vb
Option Explicit

Public Function MacroVixPhase00Probe() As String
    MacroVixPhase00Probe = "MACROVIX_PHASE_00_OK"
End Function
```

The rectangle gate passed. The approved read-only discovery found no loaded candidate or standard-directory copy of the lab project. The following is operator preparation, not permission for the probe to create or import GMS. Corel documents the [Scripts docker and **New macro project**](https://product.corel.com/help/CorelDRAW/540111130/Main/EN/Documentation/CorelDRAW-Working-with-macros.html#1016681) (published 2019 UI reference; if the installed UI differs, stop and send the applicable dialog/menu screenshot). Microsoft documents the [VBE import file types](https://learn.microsoft.com/office/vba/language/reference/user-interface-help/import-file-dialog-box).

1. In CorelDRAW, open **Tools → Scripts → Scripts**. Select the **Visual Basic for Applications** node in the docker, then **New → New macro project**. Create **`MacroVixPhase00Lab.gms`** as a new local file, with project name **`MacroVixPhase00Lab`**. Never select `GlobalMacros` or overwrite an existing file. If prompted for a location, choose a dedicated lab folder; otherwise record the actual saved path chosen by CorelDRAW.
2. Open **Tools → Scripts → Script Editor** (or right-click the VBA node and select **Show IDE**). In **Project Explorer**, select only `MacroVixPhase00Lab`. Choose **File → Import File**, select the repository's `tests/compatibility/fixtures/MacroVixPhase00.bas`, and verify that the `MacroVixPhase00` module contains only the function above. Ensure this new project contains no other executable modules or procedures. Save only the lab project. Do not run the function during setup.
3. In Project Explorer, select the imported module and use **File → Export File** to a separate `.bas` path; do not overwrite the repository fixture. Record absolute GMS and exported `.bas` paths, both SHA-256 hashes (`Get-FileHash -Algorithm SHA256 -LiteralPath <path>`), and the project/module/function displayed in the editor. The probe compares the full export with the pinned module, allowing CRLF and trailing whitespace. Leave the lab project loaded, the drawing inventory empty and macro security unchanged. If a security prompt blocks preparation or the project is protected, stop rather than change settings or bypass protection.
4. Report setup complete, with the paths, hashes, and displayed names. If a menu differs from the documented workflow, send a screenshot of that menu or dialog. Leave the function unrun.

After the operator confirms setup, revalidate the loaded metadata, fixture and recovery record. Corel's [2021 `RunMacro` API](https://community.coreldraw.com/sdk/api/draw/23/m/gmsmanager.runmacro) documents functions and subroutines and an `As Variant` return, but does not specify that this fixture's value propagates. The proposed one-shot call, **pending confirmation of both binding strings**, is `manager.RunMacro("MacroVixPhase00Lab", "MacroVixPhase00.MacroVixPhase00Probe", ref arguments)` with `object[] arguments = []`. Do not guess alternate names or retry. A returned non-string or nonexact sentinel does not pass. If exact binding or result transport cannot be verified, a separately approved, recorded VBE Immediate Window invocation of the exact verified function can demonstrate host-UI evidence while leaving COM result transport unqualified.

### One-shot probe procedure after setup

The [authorized lab run](PHASE_00_EVIDENCE.md#2026-11-28--source-verified-laboratory-vba-invocation-passed) consumed the invocation and passed. The procedure below describes the verified gate for separately authorized use; do not replay the completed run.

Rebuild and rerun the checks above without the rectangle protocol's native commands. Refresh `snapshot`, verify the single running CorelDRAW process and require a clear zero-inventory recovery record for that exact PID and start time. If a new process needs reconciliation, account for that activation before any additional discovery. Use `vba-discover` for a separate metadata check if the budget allows; it never consumes the one invocation. Require one clean, unlocked, unprotected project at the approved path. Normally require one exact module-qualified procedure. The empty-collection exception is limited to the operator-reviewed lab project, pinned hashes and exact build described in [ADR-029](adr/ADR-029.md). Missing reads or conflicting metadata do not qualify.

The local approval JSON has `ProjectPath`, `ProjectSha256`, `ExportedSourcePath`, `OperatorVerifiedLoadedProject`, `VerifiedModuleNameArgument` and `VerifiedMacroNameArgument`. The exception also requires `AllowSourceVerifiedLabBinding` and `OperatorVerifiedNoOtherExecutableCode`, based on explicit authorization and review of the entire project. With every gate satisfied, capture stdout, stderr and process snapshots around this single invocation:

```powershell
& $probe vba-run $target.Id $target.StartedUtc --allow-local-server-activation --allow-pinned-fixture `
    --fixture $absolutePinnedBasPath --vba-approval $absoluteApprovalJsonPath `
    --recovery-state $absoluteVerifiedRecoveryPath
```

Record the native call classification, managed return type/value or exception HRESULT, timing, document inventory, process identity, filter restoration and STA/reference teardown. A timeout or unconfirmed dispatch leaves the recovery record blocked; do not replace it, repeat the call or terminate CorelDRAW.
