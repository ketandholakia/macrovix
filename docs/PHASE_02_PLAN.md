# Phase 2 — Core IDE implementation plan

**Status: PLANNING.** Phase 2 implementation is **not yet authorized**. This plan was prepared under the 2026-11-30 planning authorization after Phase 1 closure ([ADR-034](adr/ADR-034.md)). Authoritative scope sources: [prompts/phase-02.md](../prompts/phase-02.md), [PROJECT_FORMAT](PROJECT_FORMAT.md), [UI_UX_SPEC](UI_UX_SPEC.md), [DATABASE_SCHEMA](DATABASE_SCHEMA.md), [IPC_PROTOCOL](IPC_PROTOCOL.md), [COREL_BRIDGE_SPEC](COREL_BRIDGE_SPEC.md), [TEST_STRATEGY](TEST_STRATEGY.md), [SECURITY_MODEL](SECURITY_MODEL.md), the Phase 1 exit review and the implemented Phase 1 source.

## Objective

Build the core MacroVix development IDE on the verified Phase 1 platform: a source-first macro workbench that supports editing **independently of a running CorelDRAW instance**, using mock, disconnected and qualified read-only native modes. The existing Studio shell, theme infrastructure, Tauri security boundaries, IPC client, trust gate, capability registry and diagnostics are reused; the Phase 1 application shell is not rebuilt.

## Approved baseline carried forward

- CorelDRAW 2021.5 x64 build 23.5.0.506; qualified production capabilities `installationDiscovery`, `readOnlyAttach`, `applicationMetadata`, `documentEnumeration`; page/layer/rectangle `unknown`; VBA `unsupported` in the production bridge.
- Phase 1 security invariants that Phase 2 must not weaken: Tauri capability allowlist (per-command grants), navigation guard, strict CSP, transport ingress gates, trust-before-dispatch, read-only native scope.
- Non-blocking deferrals approved at closure: CI runner execution, `capability_evidence` persistence, keyboard/focus component automation, service-crate extraction.

## Dependency-ordered tasks

| Seq. | Task ID | Deliverable and measurable acceptance |
|---|---|---|
| 1 | **T2-01 Workbench contracts** | Extend the deterministic codegen with a `workbench` schema: `ProjectManifest`, `RecentProject`, `EditorSession`, `WorkbenchLayout`, `WorkspaceSearchRequest/Result`, file-system command DTOs. TS/Rust/C# types + ingress validators, fmt-stable, drift-checked, golden accept/deny fixtures in all three languages. Acceptance: shared fixtures pass identically; `pnpm lint` detects drift; `cargo test -p macrovix-protocol` and the C# fixture runner pass. |
| 2 | **T2-02 Database migrations** | Migration `0003_workbench.sql`: `projects`, `recent_projects`, `editor_sessions`, `workbench_layout` per [DATABASE_SCHEMA](DATABASE_SCHEMA.md) (STRICT, FK to workspaces). Rollback/file-release proofs repeated for the new migration; grant/trust behavior unchanged. Acceptance: database tests cover creation, reopen, forced failure (file released, prior data intact). |
| 3 | **T2-03 Project & workspace services** | Rust services + typed Tauri commands behind the existing trust gate: create project (manifest from template), open (manifest validation, schema versioning, workspace registration), close, recent projects, project metadata. Manifest written to the project directory (portable, relative paths only — never absolute local paths); application metadata stays in SQLite. Acceptance: unit tests for validation (schema version, unknown fields, path shape); desktop tests prove denied operations never reach services; invalid manifests rejected with typed errors. |
| 4 | **T2-04 Secure file system** | Workspace-scoped file operations: enumerate/create/read/save/rename/move/delete/import/export. Containment via `crates/security::contained_existing_path` extended with: reparse-point/junction/symlink rejection, case-insensitive canonical comparison, reserved Windows filenames (`CON`, `PRN`, `AUX`, `NUL`, `COM1-9`, `LPT1-9`), path traversal refusal. Atomic save (temp file + `REPLACE_EXISTING` rename + fsync semantics) with crash recovery (`.macrovix-save-*` remnants cleaned or adopted). Acceptance: unit tests prove traversal/junction/reserved-name rejection; atomicity test simulates a crash between write and rename; no unrestricted filesystem command exists in the capability file. |
| 5 | **T2-05 Workbench shell** | React workbench: activity bar, project explorer sidebar (resizable), main editor area, multiple editor tabs, split-editor foundation, bottom output/diagnostics panel, status bar, command palette, application menus, keyboard shortcuts, light/dark themes, persisted layout, accessible navigation (roving focus, `aria-*`, keyboard-only operation). Acceptance: component tests for layout persistence and tab management; Playwright smoke proves startup, navigation, theme switch and layout restoration on the real window; existing Phase 1 smokes still pass. |
| 6 | **T2-06 Monaco editor integration** | Pin `monaco-editor 0.58.0` (MIT, official `microsoft1es`, published 2026-11-23 — passes the release-age policy). Local asset loading via Vite (no CDN), Monaco web workers through Vite's bundled-worker mechanism, CSP-compatible (no `unsafe-eval`; verify and record; if Monaco requires `wasm-eval` for some languages, only the minimal, documented addition is proposed for separate approval). Editor model lifecycle (create/dispose per document), basic VBA language configuration (keywords, comments, line continuation `_`), undo/redo, find/replace, selection, indentation, line numbers, word wrap, font preferences, dirty tracking. Language-server features explicitly out of scope. Acceptance: offline build contains no remote URLs; CSP unchanged unless separately approved; Playwright test edits a file, undoes, finds/replaces and verifies dirty markers. |
| 7 | **T2-07 File & document management UI** | Explorer tree over the secure file service; open/save/rename/move/delete with explicit confirmation for destructive operations; external modification conflict detection (mtime/digest before overwrite) and a resolve dialog (overwrite mine / keep theirs / compare). Acceptance: Playwright tests create, edit, save, rename and delete a file in a temp project; conflict test overwrites an open file externally and verifies the dialog; destructive operations are impossible without confirmation. |
| 8 | **T2-08 Editor session persistence** | Open-tab restoration, active document, cursor/selection/scroll, workspace layout, unsaved buffer recovery (recovery snapshots on a timer + safe shutdown flush), conflict resolution on restore, explicit save/discard/cancel workflows. Recovery data is workspace-scoped and redacted of anything but document text/positions. Acceptance: kill the app mid-edit, relaunch, verify tabs/cursor/dirty state restored; externally modified file on restore triggers the conflict flow. |
| 9 | **T2-09 Commands & search** | Centralized typed command registry (id, title, enablement, trust requirement, shortcut, menu placement); palette, menus, context menus, keyboard shortcuts derive from it; editor commands, project commands, workspace text search with results navigation and controlled replace. Enablement in the frontend never substitutes for backend authorization. Acceptance: registry unit tests (enablement/trust wiring); search test finds text across a temp project and navigates results; a trust-restricted command stays disabled and is refused server-side. |
| 10 | **T2-10 Native integration boundary** | Status surface using the qualified read-only bridge only: disconnected / mock / native-connected / native-capability-unknown / native-capability-unsupported rendered distinctly; application metadata and document enumeration within verified scope; no new live CorelDRAW activation is required or authorized. Acceptance: Playwright asserts all five states with mock and disconnected modes; native connected state proven from the recorded handshake evidence path (no new activation). |
| 11 | **T2-11 Desktop test suite** | Playwright coverage for project create/reopen, manifest validation failure, trust denial, file lifecycle, editor model lifecycle, dirty tracking, external conflicts, unsaved recovery, tab/layout restoration, search, command authorization, keyboard navigation; preservation of the Phase 0 (141 checks) and Phase 1 suites plus the three Phase 1 desktop smokes. Acceptance: all suites pass in the dev tree and a clean checkout. |
| 12 | **T2-12 Closure evidence** | Update evidence/checklist/compatibility/ADR records; final `verify.ps1` in dev tree and clean checkout; exit-gate reconciliation. Acceptance: evidence log records every command and result. |

**Build order:** T2-01 → T2-02 → T2-03 → T2-04 (contracts and services first, all testable headless), then T2-05/T2-06 in parallel on the UI layer, then T2-07/T2-08/T2-09 (behavior on top), T2-10 (thin integration), T2-11/T2-12 (suite and closure).

## Architecture

- **React component architecture**: existing `Studio` root becomes `Workbench` with providers: `WorkbenchStateProvider` (layout/tabs/reducer), `ProjectProvider` (project/workspace state), `CommandProvider` (registry), `ThemeProvider` (existing). Panels and editors are presentational and receive state via hooks; no global state library (smallest dependency set — React reducers + context).
- **Editor model management**: a `DocumentModel` per open file (URI, monaco model, dirty flag, saved digest, last-known external mtime); models disposed on tab close; recovery snapshots reference model URIs.
- **Rust service boundaries**: `crates/workbench` (project/workspace/file services over `crates/security` + `crates/database`) exposing typed Tauri commands; every command passes the existing `authorize` gate; no command accepts raw paths from the frontend — paths are workspace-relative identifiers resolved server-side.
- **Tauri command contracts**: per-command permissions added to `capabilities/main.json` (each new command requires its own `allow-*` grant — a security-relevant capability-file change that needs explicit operator approval at plan review).
- **Project manifest schema**: `macrovix.json` per [PROJECT_FORMAT](PROJECT_FORMAT.md) — `schemaVersion`, `name`, `runtime`, `entryPoints`, `sourceDirs`, `capabilities`, `requestedPermissions`; `macrovix.lock.json` for dependency pins; validation server-side; no absolute paths.
- **Database migrations**: `0003_workbench.sql` only (projects/recent/editor_sessions/layout).
- **Filesystem security model**: server-side containment (already proven pattern) + new reparse/junction/reserved-name checks; atomic save; crash-recovery files.
- **Command registry design**: single Rust-side `CommandDefinition` list serialized to the frontend at startup; enablement computed client-side from state, authorization always server-side.
- **Testing strategy**: Rust unit tests (services/security), TypeScript component tests, Playwright desktop tests (real window, temp projects), preservation suites.
- **Proposed dependency additions** (one): `monaco-editor 0.58.0` exact pin (justification: core editor requirement; MIT; official publisher; passes release-age policy). `@monaco-editor/react` is **not** added — direct integration avoids a second dependency and keeps loader control. Everything else reuses existing pinned tooling.

## Security requirements

1. New Tauri commands each get a dedicated `allow-*` permission; no wildcard grants; the capability file diff is part of the review.
2. All file operations resolve paths server-side within the trusted workspace; traversal/reparse/reserved-name refusal is server-side.
3. Frontend enablement never substitutes for backend authorization (trust gate stays authoritative).
4. No CSP weakening for Monaco without a separate, explicit approval recording the exact directive.
5. Destructive operations require explicit confirmation; recovery data contains no secrets.

## Risks

| Risk | Mitigation |
|---|---|
| Monaco CSP/worker friction in Tauri | Prototype offline CSP compatibility inside T2-06 before broad UI work; record the exact directives; escalate for approval only if strictly needed. |
| Monaco bundle size | Lazy-load the editor chunk; verify the production bundle stays offline and reasonably sized. |
| `GetIDsOfNames`-style marshaling surprises in new Tauri commands | Reuse the established typed-contract + fixture pattern from T2-01; all new commands get accept/deny fixtures. |
| External-edit races | Digest-before-overwrite check server-side; conflict dialog client-side; never auto-overwrite. |
| Scope creep into language server / forms / debugger | Explicitly deferred to later phases; the plan lists them as out of scope. |

## Deferred features (explicitly out of Phase 2)

Language server/VBA LSP (Phase 3), visual form designer and graph editor (Phase 4), runtimes/debugger (Phase 5), AI (Phase 6), packages/extensions (Phase 7), Git integration details beyond the activity-bar placeholder, native macro and C# run execution (Phase 2 exposes the API browser placeholder and the read-only capability surface only — execution requires later-phase qualification).

## Required operator approvals

1. Approval of this plan (gate to implementation).
2. Approval of the `monaco-editor 0.58.0` dependency pin and its lockfile addition.
3. Approval of the new Tauri capability grants (capability file diff).
4. Approval of any CSP directive change, if T2-06 proves one necessary.
5. Approval of the `0003_workbench.sql` migration content.

## Estimated complexity

| Task | Complexity | Notes |
|---|---|---|
| T2-01 | Medium | Established codegen pattern extended. |
| T2-02 | Small | One migration + tests. |
| T2-03 | Medium | Service + commands + validation matrix. |
| T2-04 | Large | Hardest security surface; many negative tests. |
| T2-05 | Large | Largest UI slice. |
| T2-06 | Medium-Large | Monaco/CSP/worker integration. |
| T2-07 | Medium | Tree + flows + conflict dialog. |
| T2-08 | Medium | Recovery/restore semantics. |
| T2-09 | Medium | Registry + search. |
| T2-10 | Small | Thin status surface over the qualified bridge. |
| T2-11 | Medium-Large | Desktop suite breadth. |
| T2-12 | Small | Documentation/evidence. |
