# Phase 5 — T5-08 Native CorelDRAW Qualification Plan (PROPOSED, INACTIVE)

Status: **NQ-01 & NQ-02 COMPLETE; NQ-03 COMPLETE WITH NEGATIVE OUTCOME & DEFERRED; NQ-03b UNKNOWN / BLOCKED (`CoCreateInstance` `0x00000000` in `2441.18 ms`, `PID 32920`, `HWND=0x73C0924`; `READINESS_ATTEMPT=1 STATUS=OK` in `5044.32 ms`; `INITIAL_GMS_COUNT=0`; `GMSProjects.Load` dispatched once -> `0x80010105 RPC_E_SERVERFAULT`, `lifecycle = "unknown"`, `rpcOutcome = "UNKNOWN"`, `recoveryRequired = true`, scratch & recovery marker preserved at `C:\Users\Ketan\AppData\Local\Temp\macrovix-nq03b-0fb1a4cc78f14a4ba3f1921c3faa17c9`); NQ-04 offline COMPLETE; NQ-03b, NQ-07 & NQ-08 BLOCKED (mandatory release gates per [ADR-042](adr/ADR-042.md)).**

> [!IMPORTANT]
> **NQ-03b Evidence-Based Recovery Resolution Proposal (NOT YET RESOLVED):**
> - `CorelDRW.exe` `PID 32920` has terminated (`COREL_COUNT=0`), `MacroVixPhase00Lab.gms` (`4389C8EB...`) and `GlobalMacros.gms` (`04BA5056...`) are unchanged, and `AppData\Roaming\...\Draw\GMS` contains only `elvin_Bleeds.ini` and `MacroVixPhase00Lab.gms`.
> - However, process termination and unchanged original file hashes do **not** prove that all COM/registry/temp side effects were rolled back. The `UNKNOWN` outcome, retained scratch `.gms`, and `nq03b-recovery-marker.json` (`stage: "before_load"`) remain preserved until explicit operator recovery reconciliation.

### NQ-03 Preflight & Scratch Loading Proposal
- **Process Inventory Reconciliation**: Two `CorelDRW.exe` processes (`26544` and `28588`, both `MainWindowHandle=0`) are running in Session 1 and `GetActiveObject` returned `0x800401E3` (`MK_E_UNAVAILABLE`). Previous activation went `1 -> 2` because `26544` was not registered as the active local COM server when `CoCreateInstance` was called. Operator action required: close both stale processes (confirming 0 user documents) and start one interactive CorelDRAW `23.5.0.506` instance with 0 open documents.
- **Verified Offline GMS Digests**:
  - `MacroVixPhase00Lab.gms`: `4389C8EB35B87A2CABFEC41FD155EBB340F3502CD17032BD219FF81B5A10A14B` (untouched).
  - `C:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Draw\GlobalMacros.gms`: `04BA5056D62B567FAA8FE60DE0672188F836EDFD6E99E20232E1811E6B1D6FDD` (untouched).
- **Proposed Scratch GMS Load/Unload (`NQ-03`)**: Copy `MacroVixPhase00Lab.gms` to an isolated scratch path outside CorelDRAW auto-load dirs, verify no `GMSManager.Projects` name collision, call `GMSManager.Projects.Load(scratchPath)` -> compare `VBProject.FileName` & `Protection` against `GMSManager` path/digest -> `Unload()` -> verify original lab GMS & `GlobalMacros.gms` SHA-256s unchanged.

### NQ-02 Controlled Activation & Ownership Qualification Evidence
- **Activation**: `CoCreateInstance(CLSCTX_LOCAL_SERVER)` for `{6A5C0002-73E0-4955-850D-3E7D59090A50}` returned **`S_OK` (`0x00000000`)** in `2658.37 ms`; verified `Version 23.5.0.506`, `HWND=0x16B15CE`, `OWNER_PID=28588`, `INITIAL_DOCS=0`.
- **Ownership & Proxy Corroboration**: Created disposable 2-page unsaved document (`docs=1`, `pages=2`, `path=''`); verified `Layer 1` -> `Layer.Page.Index = 1` == `Pages[1].Index` with `sameIUnknown=False` (distinct COM proxies corroborated by logical ownership).
- **Stale/Invalid Target Rejection (`NOT_DISPATCHED`)**: Master layer (`Guides`), cross-page target (`Layer 1` vs `Page 2`), page deletion (`pagesAfterDelete=1`), stale generation (`0 != 1`), and document closure (`docsAfterClose=0`) all rejected (`NOT_DISPATCHED`).
- **Reorder Finding**: `Page 2.MoveTo(1)` auto-renames default `"Page 1"`/`"Page 2"` labels to match new ordinals; therefore reorder invalidation MUST track `Page.StaticID` / stable handle identity, not `Page.Name`.
- **Cleanup**: Closed disposable document (`Dirty=false`), restored `docsAfterClose=0`, released `15/15` COM objects, restored `IMessageFilter` (`FILTER_RESTORED=True`), zero unrelated processes terminated.

Baseline preserved: **CorelDRAW 2021.5 x64, build `23.5.0.506` (Extended)**. The Phase 0 laboratory GMS and source fixture are preserved untouched. Historical fixture-only `RunMacro` evidence from Phase 0 does **not** authorize general production macro execution. Production native capabilities remain `installationDiscovery`, `readOnlyAttach`, `applicationMetadata`, and `documentEnumeration`.

## Reconciled VBE vs. `GMSManager` Dependency Sequence (`NQ-03`–`NQ-08`)

Per [ADR-041](adr/ADR-041.md), `NQ-03` established a negative capability outcome in headless `CoCreateInstance` (`GMSManager.Projects.Count = 0`, `Application.VBE -> 0x80010105 RPC_E_SERVERFAULT`), while Phase 0 established that known-source `GMSManager.RunMacro` can succeed independently of VBE enumeration. Accordingly, stages are split into **VBE-optional (`GMSManager`/source-first)** and **VBE-required (capability-gated)**:

1. **Verified scratch GMS loading (`NQ-03b` / `GMSManager` path)**: Copy `MacroVixPhase00Lab.gms` to isolated scratch dir, verify `GMSManager.Projects.Load(scratchPath)` / `Unload()`, and confirm original lab GMS & `GlobalMacros.gms` SHA-256 unchanged. *(Does not require `Application.VBE`; does not prove VBE identity.)*
2. **Project identity (`NQ-03` interactive VBE gate)**: Optional capability-gated `Application.VBE.VBProjects` `FileName`/`Protection` proof against `GMSManager.Projects`. Disabled by default unless interactive operator qualification passes.
3. **Source provenance & callable identity (`NQ-04` offline — QUALIFIED)**: Static discovery via `WorkspaceIndex` + `macrovix-vba-language` (`crates/workbench/src/callable_discovery.rs`) over verified workspace-owned `.bas`/`.cls`/`.frm` files. Discovered callables carry `DiscoveredSourceOnly` status and `authorizes_native_execution = false`.
4. **GMS round-trip limitations (`NQ-05` — VBE-required)**: Export/import `.bas`/`.cls`/`.frm`/`.frx` via `VBComponents` on disposable scratch `.gms`; remains gated behind `NQ-03` interactive VBE proof.
5. **Controlled GMS management (`NQ-06` — `GMSManager` create/load/unload)**: Bounded to scratch `.gms` paths; `GlobalMacros.gms` writes prohibited.
6. **Known-source macro execution (`NQ-07` — `GMSManager.RunMacro`)**: Source-verified callable + live `execute_native` grant + explicit consent + valid `ArtworkTarget` on disposable 1-page `.cdr`; `UNKNOWN` halts without auto-retry.
7. **Native batch execution (`NQ-08` — sequential `GMSManager.RunMacro`)**: Bounded `<= 256` disposable `.cdr` items, per-item `ArtworkTarget` + grant re-check, collision policy, halt on `UNKNOWN`.

## Proposed Interactive Operator VBE Qualification Procedure (PROPOSED — NOT EXECUTED)

Background shells (such as Antigravity's non-interactive runner) spawn headless `CoCreateInstance` servers that may not initialize the desktop VBA host (`GMSManager.Projects.Count = 0`, `Application.VBE -> 0x80010105`), whereas an interactive desktop PowerShell 7 session can attach to a user-initialized CorelDRAW window.

1. **Manual preparation (no security/registry/component changes):**
   - Confirm zero stale `CorelDRW.exe` processes (`Get-Process CorelDRW -ErrorAction SilentlyContinue`).
   - Launch CorelDRAW 2021.5 x64 (`23.5.0.506`) interactively from the Windows desktop with `0` open documents; dismiss any startup splash/dialogs; do **not** alter CorelDRAW Trust Center macro security settings or the Windows registry.
2. **Proposed interactive diagnostic commands (operator PowerShell 7 STA session, read-only, single attempt):**
   - Working directory: `D:\ketan\github\macrovix`
   - Command:
     ```powershell
     pwsh -NoProfile -STA -File tools/compatibility-runner/Invoke-InteractiveNq03Diagnostic.ps1
     ```
   - Script: [Invoke-InteractiveNq03Diagnostic.ps1](../tools/compatibility-runner/Invoke-InteractiveNq03Diagnostic.ps1) — verifies `23.5.0.506`, `CorelDRW.exe` SHA-256, `MacroVixPhase00Lab.gms` & `GlobalMacros.gms` SHA-256s, single interactive `CorelDRW.exe` process (`MainWindowHandle != 0` does **not** prove ROT registration), performs **1** read-only `GetActiveObject` ROT attach on a dedicated STA thread with `IMessageFilter` (zero `CoCreateInstance` fallback), checks `Documents.Count == 0`, enumerates `GMSManager.Projects`, and performs **1** read-only `Application.VBE` / `VBProjects` (`Name`, `Protection`, `FileName`) check without enumerating `VBComponents`.
   - **Manual VBE visibility (observational only):** The operator may manually open CorelDRAW's VBA editor to observe whether VBE is initialized in the interactive UI; this is observational only, must not alter macro security/trust/protection or execute VBA, and does not prove COM project identity.

## Independent `GMSManager` Scratch Qualification Proposal (PROPOSED — NOT EXECUTED)

Per Phase 0 evidence ([PHASE_00_ADVANCED_CAPABILITIES.md](PHASE_00_ADVANCED_CAPABILITIES.md), [PHASE_00_EVIDENCE.md](PHASE_00_EVIDENCE.md)), `GMSManager` operations do not depend on `Application.VBE` and remain independently approvable without promoting the Phase 0 fixture-only `RunMacro` exception to unrestricted native execution:

- **Exact supported `VGCoreAuto.tlb` (`B88F272E...`) signatures:**
  - `IVGGMSProjects.Load(VT_BSTR FileName, VT_BOOL CopyFile = false, VT_BOOL ForAllUsers = false) -> IVGGMSProject*` (`memid=1610743811`)
  - `IVGGMSProject.Unload() -> void` (`memid=1610743812`)
  - `IVGGMSProject.Name() -> VT_BSTR`, `FullFileName() -> VT_BSTR`, `Locked() -> VT_BOOL`, `PasswordProtected() -> VT_BOOL`
- **Live harness (awaiting explicit `-AuthorizeActivation` approval):** [Invoke-GmsScratchQualification.ps1](../tools/compatibility-runner/Invoke-GmsScratchQualification.ps1)
- **Offline policy & synthetic qualification:** `crates/execution-manager/src/gms_scratch.rs` (`gms_scratch_tests.rs` **4/4 PASS**; synthetic/mocked `GmsManagerPort` only — does not claim live `GMSManager` qualification).
- **Mandatory Release Gates vs. Optional Deferred Capabilities:**
  - *Mandatory gates:* `NQ-01` (qualified), `NQ-02` (qualified), `NQ-03b` independent `GMSManager` scratch `Load`/`Unload`, `NQ-07` known-source `RunMacro` (preserving Phase 0 fixture-only evidence without promoting it), `NQ-08` bounded native batch.
  - *Optional deferred capabilities:* `NQ-03` external VBE identity proof (deferred per `ADR-041`), `NQ-04` native VBE merge (source-first `NQ-04` offline is qualified), `NQ-05` VBE-dependent GMS `VBComponents` round-trip, `NQ-06` automated GMS management.
- **Scratch project ownership & path containment:** Copy `MacroVixPhase00Lab.gms` to an isolated MacroVix scratch path outside CorelDRAW's auto-load `GMSPath`/`UserGMSPath` directories; never target `GlobalMacros.gms`.
- **Project-name collision prevention:** Enumerate `GMSManager.Projects` first; fail closed (`NOT_DISPATCHED`) if any loaded project already shares the scratch project's `Name` or `FullFileName`.
- **Source & artifact provenance:** Record SHA-256 of the scratch `.gms` and verified workspace `.bas` source before `Load`; static discovery (`DiscoveredSourceOnly`) never authorizes execution.
- **Startup-code safety:** Only load operator-reviewed laboratory/scratch `.gms` fixtures with known zero-side-effect startup code; never enable unrestricted macro execution or alter Trust Center settings.
- **Loaded-project identity:** After `Load(...)`, verify returned `GMSProject.Name`, `FullFileName`, `Locked == false`, and `PasswordProtected == false`.
- **Cleanup, recovery & fingerprint preservation:** Call `GMSProject.Unload()`, verify `GMSManager.Projects.Count` returns to baseline, delete the scratch copy, and re-verify `MacroVixPhase00Lab.gms` (`4389C8EB...`) and `GlobalMacros.gms` (`04BA5056...`) SHA-256s unchanged; any timeout or `UNKNOWN` halts without auto-retry.

## Staged Native Qualification Sequence (Independently Approvable)

### Stage 1 (`NQ-01`): Read-only environment and installation preflight
- **Exact CorelDRAW operations**: Registry/install census discovery and non-activating COM health check (`GetHealth`, `DiscoverInstallations`).
- **Required product version & build**: CorelDRAW 2021.5 x64 `23.5.0.506` (Extended).
- **Required user preparation**: None (no CorelDRAW window required).
- **Exact disposable fixtures**: None.
- **Expected process & document inventory**: `CorelDRW.exe` count `0` (or unchanged if already open); `Documents.Count = 0` or unchanged.
- **Ownership & identity checks**: Exact executable path, file version `23.5.0.506`, and out-of-process `MacroVix.Bridge.exe` PID/proof verification.
- **Expected side effects / Mutation limits**: Zero mutations; read-only discovery only.
- **Timeout behavior**: 5,000 ms IPC timeout; fail closed.
- **Cleanup & Recovery**: Dispose bridge process; no document/GMS cleanup needed.
- **Stop conditions**: Version mismatch, unexpected running `CorelDRW.exe` spawn, or bridge crash.
- **Acceptance criteria**: Deterministic census matches `23.5.0.506` with zero COM activation.

### Stage 2 (`NQ-02`): `ArtworkTarget` hierarchy and ownership validation (`MVX-0043`)
- **Exact CorelDRAW operations**: Attach read-only, enumerate `Documents`, `Pages`, `Layers`, `MasterPage`, and verify `ArtworkTarget` handle binding.
- **Required product version & build**: `23.5.0.506` (Extended).
- **Required user preparation**: Authorized read-only attach session; operator closes unrelated production `.cdr` files.
- **Exact disposable fixtures**: Disposable 2-page `.cdr` created in scratch directory.
- **Expected process & document inventory**: Single `CorelDRW.exe` PID; exactly 1 disposable `.cdr` open.
- **Ownership & identity checks**: Verify PID, `MainWindowHandle`, process start time, `Document` identity, `Layer.Page` ownership, and master-layer exclusion.
- **Expected side effects / Mutation limits**: Read-only enumeration only; zero artwork mutations.
- **Timeout behavior**: 5,000 ms read timeout; no `SERVERCALL_RETRYLATER` mutation retry.
- **Cleanup & Recovery**: Close disposable `.cdr` without saving; release COM RCWs.
- **Stop conditions**: Stale handle accepted, master layer misclassified, or cross-document bleed.
- **Acceptance criteria**: Reorder/delete/close invalidates stale `ArtworkTarget` (`NOT_DISPATCHED`).

### Stage 3 (`NQ-03`): VBE project identity investigation (`MVX-0035`)
- **Exact CorelDRAW operations**: Read-only `Application.VBE.VBProjects` enumeration and `FileName` / `Protection` inspection.
- **Required product version & build**: `23.5.0.506` (Extended) with VBE access enabled.
- **Required user preparation**: Confirm Trust Center / VBA availability; no production GMS open.
- **Exact disposable fixtures**: Copy of Phase 0 laboratory `.gms` in isolated scratch folder (original preserved).
- **Expected process & document inventory**: Single `CorelDRW.exe`; zero production documents.
- **Ownership & identity checks**: Exact VBIDE `VBProject.FileName` to `.gms` path + SHA-256 digest match before component listing.
- **Expected side effects / Mutation limits**: Read-only; locked/protected projects fail closed without bypass.
- **Timeout behavior**: 5,000 ms; timeout aborts read without retry.
- **Cleanup & Recovery**: Unload scratch GMS; verify original Phase 0 lab GMS hash unchanged.
- **Stop conditions**: Protected project inspection attempt, ambiguous project name collision, or original lab GMS modification.
- **Acceptance criteria**: Exact path/digest proof succeeds; mismatched/protected cases fail closed.

### Stage 4 (`NQ-04`): General callable discovery (`MVX-0036`)
- **Exact CorelDRAW operations**: Read-only `VBComponents` and `CodeModule` signature scan on identity-verified scratch GMS.
- **Required product version & build**: `23.5.0.506` (Extended).
- **Required user preparation**: Stage 3 passed.
- **Exact disposable fixtures**: Scratch copy of Phase 0 lab `.gms` with known `Sub` / `Function` signatures.
- **Expected process & document inventory**: Single `CorelDRW.exe`; scratch GMS only.
- **Ownership & identity checks**: Re-verify `VBProject` identity + module digest prior to signature extraction.
- **Expected side effects / Mutation limits**: Zero code edits, zero execution; discovery grants zero execution rights.
- **Timeout behavior**: 5,000 ms per project scan.
- **Cleanup & Recovery**: Release VBIDE COM references; discard scratch GMS.
- **Stop conditions**: Any execution trigger or undocumented GMS binary write.
- **Acceptance criteria**: Extracted callables match known fixture signatures 100%.

### Stage 5 (`NQ-05`): Disposable GMS round-trip qualification (`MVX-0037`)
- **Exact CorelDRAW operations**: Export/import VB components (`.bas`, `.cls`, `.frm`/`.frx`) on a disposable scratch `.gms`, save, reopen, and diff.
- **Required product version & build**: `23.5.0.506` (Extended).
- **Required user preparation**: Stages 3–4 passed.
- **Exact disposable fixtures**: Disposable scratch `.gms` copy; original Phase 0 lab GMS untouched.
- **Expected process & document inventory**: Single `CorelDRW.exe`; zero `GlobalMacros.gms` writes.
- **Ownership & identity checks**: Target `.gms` path must resolve inside MacroVix scratch dir; never `GlobalMacros`.
- **Expected side effects / Mutation limits**: Only disposable scratch `.gms` modified.
- **Timeout behavior**: 15,000 ms; `UNKNOWN` stops sequence immediately.
- **Cleanup & Recovery**: Delete scratch `.gms` after diff; verify original lab GMS & `GlobalMacros.gms` SHA-256 unchanged.
- **Stop conditions**: Missing `.frx` pair, encoding corruption, or `GlobalMacros` touch.
- **Acceptance criteria**: Component kinds, encodings, and `.frm`/`.frx` pairs round-trip deterministically; lossy cases documented.

### Stage 6 (`NQ-06`): Controlled GMS management (`MVX-0038`)
- **Exact CorelDRAW operations**: Create, load, and unload disposable scratch `.gms` via documented `GMSManager` / VBIDE APIs.
- **Required product version & build**: `23.5.0.506` (Extended).
- **Required user preparation**: Stage 5 passed.
- **Exact disposable fixtures**: New disposable scratch `.gms` in temp workspace.
- **Expected process & document inventory**: Single `CorelDRW.exe`; scratch `.gms` loaded then unloaded.
- **Ownership & identity checks**: Path containment + SHA-256 baseline check on `GlobalMacros.gms`.
- **Expected side effects / Mutation limits**: Restricted to scratch `.gms`; no user profile GMS changes.
- **Timeout behavior**: 15,000 ms; timeout enters `UNKNOWN` and halts.
- **Cleanup & Recovery**: Unload and delete scratch `.gms`.
- **Stop conditions**: Unload failure leaving orphan GMS, or `UNKNOWN` outcome.
- **Acceptance criteria**: Clean load/unload lifecycle with zero residual state.

### Stage 7 (`NQ-07`): Known-source native execution qualification (`MVX-0045`)
- **Exact CorelDRAW operations**: Authorized `GMSManager.RunMacro` on source-verified disposable callable targeting disposable 1-page `.cdr`.
- **Required product version & build**: `23.5.0.506` (Extended).
- **Required user preparation**: Stages 1–6 passed; explicit operator consent + `execute_native` grant.
- **Exact disposable fixtures**: Disposable 1-page `.cdr` + source-verified scratch `.gms` callable.
- **Expected process & document inventory**: Single `CorelDRW.exe`, 1 disposable `.cdr`, 1 scratch `.gms`.
- **Ownership & identity checks**: Live `execute_native` grant + explicit consent + valid `ArtworkTarget` + callable digest match.
- **Expected side effects / Mutation limits**: Strictly bounded to disposable 1-page `.cdr`.
- **Timeout behavior**: Bounded `timeoutMs`; timeout/cancel after dispatch -> `UNKNOWN` (`recoveryRequired = true`, no auto-retry).
- **Cleanup & Recovery**: Close disposable `.cdr` without saving; reconcile any `UNKNOWN` state manually.
- **Stop conditions**: Revoked/expired/mismatched/stale target accepted, or unverified side effect.
- **Acceptance criteria**: Authorized run succeeds; revoked, expired, mismatched, and stale targets refused (`NOT_DISPATCHED`).

### Stage 8 (`NQ-08`): Native batch execution feasibility
- **Exact CorelDRAW operations**: Sequential bounded batch (e.g. 3 disposable `.cdr` files) using Stage 7 callable + collision policy (`fail`/`skip`/`overwriteWithApproval`).
- **Required product version & build**: `23.5.0.506` (Extended).
- **Required user preparation**: Stage 7 passed; explicit batch confirmation.
- **Exact disposable fixtures**: 3 disposable `.cdr` files + scratch output directory.
- **Expected process & document inventory**: Single `CorelDRW.exe`; max 1 active document per step, bounded `<= 256` items.
- **Ownership & identity checks**: Per-item `ArtworkTarget` / path containment + live `execute_native` grant re-checked before each item.
- **Expected side effects / Mutation limits**: Scratch output dir only; collision policy enforced.
- **Timeout behavior**: Per-item timeout; any `UNKNOWN` halts remaining batch items immediately without auto-retry.
- **Cleanup & Recovery**: Close all disposable `.cdr` files; remove scratch outputs.
- **Stop conditions**: Output collision overwrite without approval, or auto-retry after `UNKNOWN`.
- **Acceptance criteria**: Partial failure reporting, cancellation, and collision policies behave deterministically.
