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

Phase 1 production adapter status on 23.5.0.506: the qualified read-only attach adapter exists and the transport, trust and capability gates are verified, but the controlled production handshake **failed on its single authorized attempt** (host process terminated during the attach dispatch; CorelDRAW and the laboratory GMS were unchanged afterwards). Read-only production attach is therefore `UNQUALIFIED` until a re-authorized attempt passes with complete cleanup evidence; only the Phase 0 probe results remain qualified native evidence for this build. See [ADR-033](adr/ADR-033.md) and [Phase 1 evidence](PHASE_01_EVIDENCE.md).
