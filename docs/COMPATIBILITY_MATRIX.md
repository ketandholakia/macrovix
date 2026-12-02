# MacroVix — Compatibility Matrix

Status: proposed baseline v0.1; native capabilities require qualification.

| Release | Target tier | Evidence |
|---|---|---|
| 2018 and older | Deferred | Not tested |
| 2019-2022 | Extended | Graphics Suite 2021.5 x64, 23.5.0.506 only: three local-server attachments and one-normal-page disposable lifecycle, ownership and mm/in/pt rectangle tests accepted. GMS paths and loaded project enumeration verified. One pinned zero-argument VBA function invoked through `RunMacro` and returned the exact string sentinel using operator-reviewed source binding; the native macro collection was empty. General macro discovery, arbitrary invocation and GMS round-trip remain unqualified. Filter lifecycle verified; live retry untested. ROT unavailable in the tested context. See [Phase 0 evidence](PHASE_00_EVIDENCE.md). |
| 2023-2026 | Primary | `NOT_INVESTIGATED` on a licensed Primary installation (none observed). Follow the [per-build qualification procedure](PHASE_00_EXIT_REVIEW.md#repeatable-primary-tier-qualification-procedure). |
| Future | Discovery | Not tested |
Record exact build, edition, bitness, OS, typelib GUID/version, test ID, result, date and evidence path. Capabilities: document/shape automation, events, native macro execution, GMS import/export, VBA project access, native debugger, UserForms, docker, recording, undo grouping and metadata extraction. States: verified, extracted, unsupported, unknown. Only verified operations may be advertised as supported; unknown is not false evidence of absence.

Tier labels are qualification priorities. Gate by verified capability on the exact build and configuration. Extended-tier evidence never qualifies a Primary build; use a separately licensed installation and record separate evidence for each tested Primary build.

The 2026-11-29 decision approves 23.5.0.506 as the initial development/native integration baseline within the documented scope. It does not qualify any other build. Primary-tier qualification is a compatibility and release gate before advertising support, not a prerequisite for Phase 1. See [ADR-031](adr/ADR-031.md).

Advanced 23.5.0.506 results: VBE root and named project metadata `VERIFIED_LIVE`; VBIDE component/source access `BLOCKED` on a filename mismatch. Forms and native recorder/debugger UI are `DOCUMENTED_UNTESTED`; event and plugin signatures are `VERIFIED_OFFLINE`. External debugging, embedded Companion, recorder automation and multipage mutation remain unqualified. See the [full evidence classifications](PHASE_00_ADVANCED_CAPABILITIES.md).

Phase 1 production adapter status on 23.5.0.506: **QUALIFIED (read-only)** on 2026-11-29. The authorized production handshake passed end to end on the verified laboratory instance (PID 30372, build 23.5.0.506 x64): local-server activation `S_OK` (7.4588 ms), window ownership verified, application version/name read, `Documents.Count = 0`, message filter restored, 3/3 COM references released, unchanged census, unchanged laboratory GMS digest, zero mutations and zero VBA invocations. Verified read-only operations: `installationDiscovery`, `readOnlyAttach`, `applicationMetadata`, `documentEnumeration`. Page/layer enumeration and rectangle creation remain `unknown` (not authorized for the handshake); VBA execution stays `unsupported` in the production bridge. Evidence: [ADR-033](adr/ADR-033.md), [Phase 1 evidence](PHASE_01_EVIDENCE.md), `evidence/native-handshake-20261129-201833*`.

Phase 5 `NQ-03` VBE identity update on 23.5.0.506 (2026-12-02):
- Headless `CoCreateInstance(CLSCTX_LOCAL_SERVER)` (`0x00000000` `S_OK`, `1725.96 ms`, `PID 25976`, `0` documents): `GMSManager.Projects.Count = 0` and `Application.VBE` raised `0x80010105` (`RPC_E_SERVERFAULT`).
- Interactive PowerShell 7.7.0 STA ROT probe (`Invoke-InteractiveNq03Diagnostic.ps1`, `PID 6556`, `Session 1`, `HWND=0x22901E0`, `CorelDRAW 2021.5 - Welcome Screen`): `FILTER_REGISTER_HR=0x00000000`, `ROT_ATTACH_STATUS=FAILED HRESULT=0x800401E3` (`MK_E_UNAVAILABLE`), `DIAGNOSTIC_EXIT_CODE=3`, GMS SHA-256s unchanged.
- **Final `NQ-03` decision:** Interactive ROT attachment is unavailable in the tested environment; headless `Application.VBE` failed with `RPC_E_SERVERFAULT`; interactive VBE identity remains unqualified; general VBE support is not proven universally unavailable. Further external VBE identity qualification is **deferred** per accepted [ADR-041](adr/ADR-041.md). `NQ-02` multipage ownership (`ArtworkTargetValidator` + disposable 2-page `Layer.Page` corroboration) is qualified within its tested scope. See [Phase 5 evidence](PHASE_05_EVIDENCE.md).
