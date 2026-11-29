# MacroVix — Feasibility Report

Status: proposed baseline v0.1; native capabilities require qualification.

## Current status
CorelDRAW Graphics Suite 2021 x64, build 23.5.0.506, is the approved Extended-tier lab target. Read-only attachment, application metadata, and empty document enumeration are verified for this installation via local-server activation. See [Phase 0 evidence](PHASE_00_EVIDENCE.md) for the reproducible log and [checklist](PHASE_00_CHECKLIST.md) for remaining gates.
| Probe | Evidence required | Status |
|---|---|---|
| Installation/registration discovery | exact executable, ProgID, CLSID and x64 registry evidence | Verified on lab build 23.5.0.506 |
| Type-library discovery | exact file identity, format and type names | `extracted`: two x64 file libraries, version 23.5 |
| STA/message dispatch | x64 diagnostic posts and receives Windows work on a separate COM STA | Verified in the standalone diagnostic and in all three live sessions |
| Live attachment and disconnection | three independent end-to-end attempts with verified COM window-owner PID, build and release | **3/3 passed** via explicit local-server activation after correcting build validation. Each released 3/3 owned scopes with normal STA shutdown. Both ROT lookups remain `MK_E_UNAVAILABLE`. |
| Read-only application and document/page/layer/shape enumeration | tested COM property reads after identity verification | Verified for the application and one-page disposables, including normal/master layer collections, an empty shape inventory and the single-rectangle layer/page readback. |
| Artwork target identity | owned document and exclusive layer ancestry | Corrected selector passed read-only confirmation on a one-normal-page disposable. Different page COM identities are corroborated with independent ownership and reciprocal membership. |
| STA automation | repeatable disposable rectangle and inspection | Fresh COM baseline reconciled to zero. All three corrected mm/in/pt cases passed within 0.01 mm per edge; 30 rejected requests did not dispatch. Each case restored zero documents and released all owned scopes. |
| COM resilience | STA-scoped filter, bounded safe retry and lifecycle recovery | Live filter installed/restored during ordinary reconciliation reads; no live rejection callback. Offline policy fixtures cover retries and replay prohibition, including `Close`. |
| Macro execution | existing authorized macro result | **Passed for one pinned lab VBA function** on 23.5.0.506. Operator-reviewed source binding supplied the fixed project and callable names despite an empty native macro collection. `RunMacro` returned the exact `System.String` sentinel once; document inventory and GMS integrity were unchanged, with normal COM/STA cleanup. |
| GMS/VBE | lossless module round-trip or documented limitation | `VERIFIED_LIVE` GMS discovery, VBE 7.01, named lookup and state getters. `BLOCKED` component/source access by VBIDE `FileName` mismatch; whole-project round-trip unqualified. Operator export of one module matched the pinned fixture. |
| UserForms | native import/export fidelity | `DOCUMENTED_UNTESTED` VBIDE/MSForms routes and native file workflow; standalone Form IR and operator exchange `FALLBACK_PROPOSED`. |
| Docker/Companion | supported integration and lifecycle | `VERIFIED_OFFLINE` installed add-in interfaces/metadata; custom deployment and lifecycle `BLOCKED` pending a verified vendor contract. Standalone Studio remains the baseline. |
| Debugger | native or external integration | `DOCUMENTED_UNTESTED` native UI; external API `BLOCKED`; run/log and native handoff `FALLBACK_PROPOSED`. |
| Recorder and events | observed native coverage | `DOCUMENTED_UNTESTED` native recorder UI; event signatures `VERIFIED_OFFLINE`; native automation and event delivery unqualified. Typed broker action recording `FALLBACK_PROPOSED`. |
| Multipage / Primary-tier | separate ownership and per-build qualification | `BLOCKED` for native support claims. Test procedures and stop gates recorded in the exit review. |
Record environment, commands, expected/actual result, logs and cleanup. If unavailable, choose fallback and update ADR. Never mark mock results native verified.

See the [classified findings](PHASE_00_ADVANCED_CAPABILITIES.md) and [Phase 0 exit review](PHASE_00_EXIT_REVIEW.md). Phase 0 is complete. The reviewer approved the exact Extended-tier lab installation as the initial development baseline and accepted the initial fallback approaches. Primary-tier claims still require separate licensed qualification before release. Historical failures remain in the evidence log.
