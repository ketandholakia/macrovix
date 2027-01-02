# MacroVix — Backlog

Status: Phase 0–4 COMPLETE ([ADR-031](adr/ADR-031.md), [ADR-034](adr/ADR-034.md), [ADR-036](adr/ADR-036.md), [ADR-039](adr/ADR-039.md), [ADR-040](adr/ADR-040.md)); Phase 5 IN PROGRESS (`T5-01`..`T5-04`, `T5-06`, `T5-07` offline/mock complete). Native capabilities require qualification.

| ID | Phase | Task | Status |
|---|---|---|---|
| MVX-0001 | 0 | Discover installations; prove STA attach and disposable shape; probe VBA/GMS/forms/debugger/Companion | Complete; see [ADR-031](adr/ADR-031.md) |
| MVX-0002 | 1 | Initialize toolchains | Complete; all five smoke tests passed. See [evidence](PHASE_01_EVIDENCE.md). |
| MVX-0003 | 1 | contracts | Per-method bridge schemas, TS/Rust/C# generation, 43 shared fixtures and the transport ingress gate pass; drift-checked. |
| MVX-0004 | 1 | mock bridge | Implemented with deterministic scenarios including `mock.fault.badResult` and `mock.fault.dispatchThrow`; Playwright coverage of the mock-connected UI passes. |
| MVX-0005 | 1 | authenticated IPC | Implemented; ten cross-process tests pass including handshake-replay and second-client-busy negatives. |
| MVX-0006 | 1 | settings and trust | Trust enforced at the Rust boundary before dispatch; scoped grants persist; diagnostics persisted and rotated. |
| MVX-0007 | 2 | Workbench | **Complete** (Phase 2 closure): shell, explorer, tabs, search, session/layout persistence, editor groups with splits, command palette, menus/context menus, 38/38 real-window checks. MVX-0012 tracks the stylesheet-element CSP limitation. |
| MVX-0008 | 2 | project files | **Complete** (Phase 2 closure): persistence, encoding-aware editing with refusal semantics, recovery autosave/restore/compare/discard, conflict diff workflows, controlled replacement, FRM/FRX integrity guards. |
| MVX-0009 | 2 | Monaco | **Complete** (Phase 2 closure, [ADR-037](adr/ADR-037.md)): local worker bundle, model registry, VBA language, editor groups, real-window evidence; stylesheet-element limitation tracked in MVX-0056. |
| MVX-0010 | 2 | API browser | **Complete (static local-only scope, T3-09)**: static metadata browser/inspector over local-only `23.5.0.506` dataset (728 types / 5,212 members); live COM inspection remains deferred. |
| MVX-0011 | 2 | native macro and C# run | Planned (execution requires qualification beyond Phase 3; deferred to Phase 5) |
| MVX-0012 | 3 | VBA parser/LSP | **Complete** (T3-01..T3-07, T3-10): lexer, recovery parser, resolution, bounded workspace index, diagnostics/completion/hover/signature/symbols, report-only rename impact. |
| MVX-0013 | 3 | metadata | **Complete** (T3-08..T3-09): version-selected, provenance-tagged local-only metadata store and read-only extractor. |
| MVX-0014 | 3 | inspector | **Complete (static metadata scope, T3-09)**: static descriptor inspector; live COM object inspection remains out of scope until native qualification. |
| MVX-0015 | 3 | Git and tests | **Complete** (T3-11..T3-14): contained read-only Git status/diff, authorized local stage/commit (ACL 29, [ADR-038](adr/ADR-038.md)), 71 workbench / 6 Git inspection / 19 Git mutation checks, fresh-clone `verify.ps1`. |
| MVX-0016 | 4 | Form IR/runtime | **Complete (Phase 4 exit review)**: Form IR v1, Rust validator (`forms.rs` 4/4), static `WorkspaceIndex` event resolution, Form Designer, Property Inspector, allowlisted React Preview, `ProjectService` persistence. |
| MVX-0017 | 4 | graph editor/interpreter | **Complete (Phase 4 exit review)**: `crates/workflow-engine` (6/6), bounded interpreter (`10,000` steps, `loop <= 1000`), typed action recording, Workflow Graph Designer, `visual-acceptance.mjs` (11/11). |
| MVX-0018 | 5 | Python/VB.NET/JS | **Complete (Phase 5 exit review, [ADR-053](adr/ADR-053.md), Option B scope)**: Node v26.13.1 ESM-closure workspace scripts (Stage C 22/22), prebuilt .NET closure (Stage D 12/12), Python 3.13.16 stdlib-closure workers (Stage E 22/22), and controlled C#/VB.NET workspace build (F1 21/21, recovery 16/16, F1-R8 VB 20/20, [ADR-051](adr/ADR-051.md)); production external batch dispatch remains gated ([ADR-050](adr/ADR-050.md)). |
| MVX-0019 | 5 | DAP | **Complete (delivered scope, Phase 5 exit review)**: mock DAP adapter + Debug UI (T5-03/T5-07); F2-R1 live `netcoredbg 3.2.0-1092` host qualification **33/33** ([ADR-048](adr/ADR-048.md)); production dispatch gate `NETCOREDBG_DEBUGGER_ENABLED = false`; debugpy live-qual prep (A2-prep, MVX-0059) and Node `--inspect` adapter (A3, MVX-0060) deferred as accepted limitations ([ADR-044](adr/ADR-044.md)). |
| MVX-0020 | 5 | batch | **Complete (delivered scope, Phase 5 exit review)**: mock batch engine (T5-06) + Batch UI (T5-07); external mixed-runtime batch implemented with the durable recovery chain ([ADR-047](adr/ADR-047.md); F3-R0 26/26, F3-R1 31/31); production dispatch gate `EXTERNAL_BATCH_ENABLED = false` (activation is a separate operator decision). |
| MVX-0021 | 5 | verified GMS | **Complete (delivered scope, Phase 5 exit review)**: T5-08 native qualification not executed; verified GMS remains disabled under Option B ([ADR-044](adr/ADR-044.md), [ADR-053](adr/ADR-053.md)); native gates `NQ-03b`/`NQ-07`/`NQ-08` preserved as mandatory gates; deferred items MVX-0037/0038/0040/0041 unchanged. |
| MVX-0022 | 6 | Provider adapters | **Complete (offline scope, [ADR-060](adr/ADR-060.md))**: provider trait and mock; network adapters are MVX-0062 |
| MVX-0023 | 6 | context | **Complete (offline scope)**: bounded, redacted, consent-gated context; further panel choices are MVX-0067 |
| MVX-0024 | 6 | tools | **Complete (offline scope)**: deny-by-default registry with per-call approval; gaps are MVX-0064..0066 |
| MVX-0025 | 6 | diff approval | **Complete**: revision-bound proposals applied only after two approvals; unreachable in the app until MVX-0064 |
| MVX-0026 | 7 | Packages | Planned |
| MVX-0027 | 7 | extensions | Planned |
| MVX-0028 | 7 | CLI | Planned |
| MVX-0029 | 7 | installer | Planned |
| MVX-0030 | 7 | optional Hub design | Planned |
| MVX-0031 | 8 | Security | Planned |
| MVX-0032 | 8 | performance | Planned |
| MVX-0033 | 8 | accessibility | Planned |
| MVX-0034 | 8 | compatibility and signing | Planned |

Tasks depend on previous phase gate. Each task requires relevant tests, documented actual outcomes and acceptance criteria from the phase prompt.


## Accepted non-blocking deferrals (Phase 2 closure, 2026-11-30)

| ID | Task | Acceptance criteria | Target milestone |
|---|---|---|---|
| MVX-0055 | Editor group drag-resize handles | Drag handles adjust group widths/heights; persisted in the layout snapshot; keyboard-resizable alternative documented. | Phase 4 or backlog sprint |
| MVX-0056 | Monaco stylesheet-element CSP limitation | The three Monaco `<style>` element injections remain blocked by `default-src 'self'` (non-blocking visual limitation, measured in [ADR-037](adr/ADR-037.md)); accepted unless a mandatory functional blocker requires a broader exception. | Revisit on Monaco upgrade |
| MVX-0057 | CI runner registration and execution | Self-hosted runner registered; `verify.ps1` runs in CI on push with published artifacts. | Infrastructure workstream |
| MVX-0058 | Live qualified native status | The qualified read-only native connection state renders when an operator-issued native grant exists; recorded evidence never presented as live. | With native qualification phases |

## Accepted deferrals (Phase 5 closure, 2026-12-29)

| ID | Task | Acceptance criteria | Target milestone |
|---|---|---|---|
| MVX-0059 | debugpy live-qualification preparation (A2-prep, deferred with [ADR-044](adr/ADR-044.md)/[ADR-053](adr/ADR-053.md)) | Prepare and qualify a scoped debugpy adapter under the existing containment/recovery model (loopback bind, venv SHA lock, DAP lifecycle, watchdog evidence); production activation remains a separate operator decision. | Phase 5+ backlog / on demand |
| MVX-0060 | Node `--inspect` debugger adapter (A3, deferred with [ADR-044](adr/ADR-044.md)/[ADR-053](adr/ADR-053.md)) | Restricted Node inspector adapter with F2-R1-parity containment, deadlines, and recovery gates; production activation remains a separate operator decision. | Phase 5+ backlog / on demand |
| MVX-0061 | Sibling codegen generators: latent 53-bit bound-emission gap (found by T6-01 drift fixtures) | Align `protocol/bridge/workbench/language/visual/execution.mjs` with the corrected `ai.mjs` conditions: the C# inline-integer branch skips bounds when `max >= INT_MAX` (workbench `size` `0..2^53-1` is currently unbounded in C#), and the Rust/C# `$ref`-referenced integer branches skip when a declared `maximum` equals `2^53-1` (no current schema user; `TimeoutMs` is unaffected). No fixture drift exists today; fix requires regeneration plus full-suite re-run. | Phase 6 backlog / before any schema reuses those shapes |

## Accepted deferrals (Phase 6 closure, 2027-01-01)

| ID | Task | Acceptance criteria | Target milestone |
|---|---|---|---|
| MVX-0062 | Local-endpoint and cloud adapters | Dependency report (Gate 3) and per-provider egress approval (Gate 4); egress from Rust only, disabled by default | Phase 6 follow-up / on demand |
| MVX-0063 | Provider settings and key entry | Keys go only to the OS vault; any new command passes a permission-diff approval | Done 2027-01-01 (`F-02`), mock only |
| MVX-0064 | Granting workspace trust | Separate approved proposal; tools and apply become reachable only by explicit operator action | Before AI tools are usable |
| MVX-0065 | Return tool results to the provider | Redacted, bounded results reach the next turn; covered by injection tests | With MVX-0062 |
| MVX-0066 | Validate/build/test AI tools | Only through the existing gated build path | Phase 6 follow-up / on demand |
| MVX-0067 | More context choices in the panel | Editor selection, diagnostics and API metadata, each shown in the preview | Phase 6 follow-up / on demand |
| MVX-0068 | AI bindings accept what the AI schema refuses | Rust and C# do not check enum fields or list limits inside AI objects, and `ai.schema.json` states `tailCharset` without a `pattern`. Turn on the generator's `strict` option for `ai` and check callers | Found in T7-01 |

## Deferred native qualification

The target phases below schedule investigation and qualification; live tests still require scoped authorization. P0 is a gate for the affected release claim, P1 is high-priority enabling work, and P2 is optional integration. No original product requirement is removed.

| ID | Target phase | Priority | Task and dependencies | Acceptance criteria | Release impact |
|---|---|---|---|---|---|
| MVX-0035 | 3 | P1 | Reconcile VBE project identity. Depends on qualified bridge, GMS metadata and an approved lab-only diagnostic. | Establish a documented identity mapping or same-file proof between VBIDE and the loaded GMS; test mismatch, protected and ambiguous cases before component access. No name-only match or trust change. (`NQ-03` headless `CoCreateInstance` -> `0x80010105 RPC_E_SERVERFAULT`; interactive ROT -> `0x800401E3 MK_E_UNAVAILABLE`; deferred per [ADR-041](adr/ADR-041.md)). | Direct VBE reads/sync disabled; optional deferred capability. |
| MVX-0036 | 3 | P1 | General VBA callable discovery. Depends on MVX-0012/0013, qualified GMS metadata and optionally MVX-0035. | Source-first static discovery qualified offline via `WorkspaceIndex` + `macrovix-vba-language` ([ADR-041](adr/ADR-041.md)); native merge requires verified project/revision provenance; test collisions, stale generations, argument metadata and absent native entries. Discovery grants no execution rights. | General callable browser/binding claims gated; fixture remains isolated. |
| MVX-0037 | 5 | P1 | GMS round-trip verification. Depends on approved scratch project and supported native workflow. | Reopen a separately saved copy; compare component kinds, attributes, encoding, references and form resource pairs; unchanged original hashes; document lossy cases. | No lossless or broad round-trip claim until verified. |
| MVX-0038 | 5 | P2 | Automated GMS management. Depends on MVX-0035/0037 and verified native create/load/save/unload paths. | Test owned scratch operations, unsaved/protected denial, collisions, cancellation and operator recovery; no undocumented binary writes. | Manual workflow remains default; automation gated per build. |
| MVX-0039 | 4–5 | P2 | Native UserForms interoperability. Depends on Form IR, scratch GMS and verified native route. | Validate `.frm`/`.frx` pairing, control and event fidelity, missing dependencies, lifecycle and DPI on exact targets; report unmappable behaviors. | Modern forms ship independently; no automatic compatibility claim. |
| MVX-0040 | 5 | P2 | Advanced VBA debugging. Depends on MVX-0019 and a documented verified integration or approved tracing fixture. | Record supported break/step/watch/stack operations or prove source-mapped tracing in an approved copy with semantic/error tests; unsupported controls remain disabled. | Initial run/log/handoff scope remains available; advanced features gated. |
| MVX-0041 | 5 | P2 | Native macro recording. Depends on a supported recorder path and approved scratch target; independent of typed action recording. | Verify recorder start/stop or operator handoff, generated VBA export, event coverage and no `GlobalMacros` writes. | No claim of capturing arbitrary CorelDRAW interactions through MacroVix recording. |
| MVX-0042 | 7 | P1 | Companion deployment qualification. Depends on vendor contract, licensing, signing and authenticated transport. | Prove exact-build install/load/session pairing/unload/rollback; test incompatible peer and either exit order; Studio starts independently. | Embedded Companion ships only on qualified routes. |
| MVX-0043 | 2+ | P1 | Multipage ownership qualification. Depends on qualified bridge and [separately authorized fixture protocol](PHASE_00_EXIT_REVIEW.md#separately-authorized-native-tests). | Prove unique live ownership across pages/master projections and invalidation after reorder, delete, closure and generation changes; denied/stale requests leave inventory unchanged. | Keep single-normal-page guard until independently validated. |
| MVX-0044 | 8 or earlier compatibility cycle | P0 | Primary-tier compatibility. Depends on a separately licensed install and the [per-build protocol](PHASE_00_EXIT_REVIEW.md#repeatable-primary-tier-qualification-procedure). | Capture exact edition/build/bitness/environment and pass approved operations, teardown and negative tests per advertised build. | Blocks support claims for those builds; does not block Phase 1. |
| MVX-0045 | 2 | P0 | Production native execution authorization. Depends on trust, verified binding/target identity and qualified transport; consume general registry results only when later available. | Bind actor/workspace/project revision/callable/target/capability/expiry to consent; test denied, stale, revoked, mismatched and uncertain operations, audit and no replay. No Phase 0 fixture exception in production code. | Blocks shipping native execution until the authorization path passes. |
| MVX-0046 | 2 | P1 | Phase 2 workbench shell (T2-05). Depends on Phase 1 closure. | Activity bar, explorer, tabs, splits, panels, palette, menus, shortcuts, themes, persisted layout and accessible navigation with real-window Playwright coverage. | Blocks the core IDE milestone. |
| MVX-0047 | 2 | P1 | Secure project/workspace/file services (T2-03/04). Depends on Phase 1 trust enforcement and `0003_workbench` migration. | Create/open/close/recent with manifest validation; workspace-scoped file operations with traversal/reparse/reserved-name refusal, atomic save and crash recovery; denied operations never reach services. | Blocks source-first editing. |
| MVX-0048 | 2 | P1 | Monaco 0.58.0 integration (T2-06). Depends on the approved dependency pin and any CSP decision. | Local assets, bundled workers, CSP-compatible, model lifecycle, dirty tracking, basic VBA configuration, disposal; offline build contains no remote URLs. | Blocks the editor milestone. |
| MVX-0049 | 2 | P1 | Editor session persistence (T2-08). Depends on MVX-0047/0048. | Tab/cursor/selection/scroll restoration, unsaved buffer recovery, external-conflict resolution on restore. | Blocks reliable daily use. |
| MVX-0050 | 2 | P2 | Command registry and workspace search (T2-09). Depends on MVX-0046/0047. | Typed registry driving palette/menus/shortcuts; workspace search with navigation and controlled replace; enablement never substitutes for backend authorization. | Blocks productivity milestones. |
| MVX-0051 | 2 | P2 | CI runner registration and execution (task 17 deferral, approved). Depends on operator runner setup. | Run 46275351905-style dispatch completes on the pinned runner; record actual results. | Blocks automated enforcement. |
| MVX-0052 | 2 | P2 | Persist per-install capability evidence rows to `capability_evidence` (task 10 deferral, approved). Depends on the qualified handshake. | Registry admissions write evidence rows; tests prove persistence and generation binding. | Removes a manual-evidence dependency. |
| MVX-0053 | 2 | P2 | Keyboard/focus component automation (task 03 deferral, approved). Depends on the workbench shell. | Component tests cover keyboard navigation and focus restoration. | Blocks accessibility milestone. |
| MVX-0054 | 2 | P2 | Service-crate extraction refactor (task 04 deferral, approved). Depends on Phase 2 service code stabilizing. | Desktop crate keeps only thin commands; services live in a dedicated crate with fake-dependency tests. | Non-blocking refactor. |
