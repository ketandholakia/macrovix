# Phase 4 — Visual forms and workflows implementation plan

Status: **T4-12 IN PROGRESS (NO-GO for formal closure)** (`T4-01`..`T4-11` accepted; active `main`-window ACL is **33**). See [PHASE_04_EXIT_REVIEW.md](PHASE_04_EXIT_REVIEW.md) and proposed [ADR-040](adr/ADR-040.md).

Authoritative scope: [prompts/phase-04.md](../prompts/phase-04.md) (Form IR/runtime, graph editor/interpreter; acceptance = validated visual automation) reconciled against [FORM_DESIGNER.md](FORM_DESIGNER.md), [WORKFLOW_ENGINE.md](WORKFLOW_ENGINE.md), [PROJECT_FORMAT.md](PROJECT_FORMAT.md), [SECURITY_MODEL.md](SECURITY_MODEL.md), [UI_UX_SPEC.md](UI_UX_SPEC.md), [TEST_STRATEGY.md](TEST_STRATEGY.md), [BACKLOG.md](BACKLOG.md) (`MVX-0016`, `MVX-0017`, `MVX-0039`, `MVX-0055`), [contracts/form.schema.json](../contracts/form.schema.json), and [contracts/workflow.schema.json](../contracts/workflow.schema.json).

## 1. Objectives and boundaries

Deliver validated, standalone-capable visual automation tools on top of the closed Phase 0–3 workbench:

1. **Form IR & Visual Form Designer**: declarative JSON form documents (`forms/*.form.json`), allowlisted control set, canvas/toolbox/selection/resize/alignment, property inspector, hierarchy & tab order, undo/redo, and isolated WebView preview.
2. **Typed Event Binding**: declarative event-handler references validated statically against the Phase 3 VBA `WorkspaceIndex` and mock workflow targets — without executing VBA or modifying source files automatically.
3. **Workflow IR & Visual Graph Designer**: declarative typed graph documents (`workflows/*.workflow.json`), node/port/edge validation, explicit bounded loop nodes, and a graphical node-edge editor.
4. **Bounded Workflow Interpreter & Typed Action Recording**: deterministic offline/mock simulation engine with step limits, cancellation, redacted per-node I/O traces, and a typed action-recording model (strictly separated from native CorelDRAW recording).

Hard boundaries preserved throughout Phase 4:

- **No CorelDRAW activation, VBA execution, or GMS modification** unless separately authorized under a future native-qualification gate.
- **No native `.frm`/`.frx` rewriting or automatic UserForm export** (`MVX-0039` remains deferred/separate; existing Phase 2 `.frm`/`.frx` companion guards remain intact).
- **Exact 29-entry production ACL preserved during planning**; any new Tauri command requires a separate incremental permission-diff review and approval.
- **No CSP weakening**: `apps/studio/src-tauri/tauri.conf.json` keeps `default-src 'self'; connect-src ipc: http://ipc.localhost; style-src-attr 'unsafe-inline'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'` ([ADR-037](adr/ADR-037.md)).
- **No arbitrary HTML/JS/eval** in form preview, workflow expressions, or action recording.

## 2. Proposed architecture

```mermaid
flowchart TD
    UI[React Workbench: Form Designer + Workflow Designer] --> AD[Typed Adapters + Undo/Redo]
    AD --> CMD[Tauri Main-Window Commands]
    CMD --> AUTH[Rust Trust & Grant Gate]
    AUTH --> WB[crates/workbench: ProjectService ADR-035 + Form/Workflow IR Validation]
    AUTH --> IDX[Phase 3 WorkspaceIndex: Event Handler Resolution]
    AUTH --> WFE[crates/workflow-engine: Graph Validator + Bounded Interpreter]
    WB --> FS[forms/*.form.json & workflows/*.workflow.json]
    WFE --> SIM[Mock / Offline Execution Context + Redacted Traces]
```

### A. Visual form document architecture

- **Storage**: Source-first JSON files under `forms/<name>.form.json` in registered projects, read and saved via existing Phase 2 `ProjectService` ([ADR-035](adr/ADR-035.md) handle-based containment, `mvxrev-` revision tokens, encoding UTF-8, recovery buffers).
- **Schema (`contracts/form.schema.json`, `schemaVersion: 1`)**:
  - Top-level: `schemaVersion` (`1`), `id`, `name`, `title`, `width` (> 0), `height` (> 0), `controls` (array).
  - Control node: `id`, `type` (allowlisted enum), `name`, `bounds` (`x`, `y`, `width` > 0, `height` > 0 in logical pixels), `tabIndex` (optional non-negative integer), `properties` (typed per control), `events` (map of event name → typed handler ref string), `children` (permitted **only** on container types `groupBox` and `panel`).
- **Resource limits** (enforced in Rust before full deserialization/validation):
  - Max document size: **1 MiB** (`1,048,576` bytes).
  - Max controls per form: **256**.
  - Max container nesting depth: **8**.
  - Max event bindings per form: **256**.
  - Unique `id` and case-insensitive unique `name` across the entire form.

### B. Visual form designer & controls

- **Approved initial control set (Milestone 1)**:
  - Display/Input: `label`, `textInput`, `multilineInput`, `button`, `checkbox`, `radioButton`, `comboBox`, `listBox`, `numericInput`.
  - Containers: `groupBox`, `panel`.
- **Deferred controls (Milestone 2 / gated)**: `slider`, `progressIndicator`, `tabs`, `image` (requires strict workspace-relative asset containment, MIME/header validation, and zero remote/SVG-script URIs).
- **Mandatory designer features**:
  - Design canvas (logical px, zoom 50%–200%, 8 px snap-to-grid toggle, alignment guides).
  - Toolbox insertion (click-to-place or drag-to-canvas).
  - Single & multi-selection (`Ctrl+Click`, marquee box), drag-move, 8-point resize handles, align/distribute actions.
  - Property inspector: grouped (`Layout`, `Appearance`, `Behavior`, `Events`), typed editors (string, number with range, boolean, enum, color hex, font size/weight), multi-select shared-property editing, reset-to-default.
  - Component hierarchy outline, z-order (`bringForward`, `sendBackward`), tab-order editor.
  - Keyboard interaction (arrow nudge, `Shift+Arrow` 8 px nudge, `Delete`, `Ctrl+Z`/`Ctrl+Y` undo/redo, `Ctrl+C`/`Ctrl+V`/`Ctrl+D` copy/paste/duplicate, `Tab` focus traversal).
  - Dirty-state, conflict diff, and recovery buffer integration via existing workbench model lifecycle.

### C. Form preview & typed event binding

- **Preview Architecture (Allowlisted React Component Rendering)**:
  - Toggleable `Design` / `Preview` mode inside the **existing application WebView** using **allowlisted React control components only** (not a separate OS process or independent WebView context).
  - Zero `innerHTML`, zero `dangerouslySetInnerHTML`, zero `<script>`, zero remote URLs, zero VBA execution.
  - Interactive preview simulates control state changes and records triggered events in a bounded preview event log (or invokes the offline workflow simulator if bound to a local workflow).
- **Typed Event Binding**:
  - Supported events per control type (e.g. `button`: `onClick`; `textInput`/`numericInput`/`comboBox`/`listBox`: `onChange`; `checkbox`/`radioButton`: `onChange`; form: `onLoad`, `onClose`).
  - Handler reference format: `vba:<Module>.<Procedure>` or `workflow:<workflowId>`.
  - Static resolution against Phase 3 `WorkspaceIndex` reports `resolved`, `missing`, or `ambiguous` diagnostics in the inspector and Problems panel without modifying VBA source.

### D. Visual workflow designer & bounded interpreter

- **Storage**: Source-first JSON files under `workflows/<name>.workflow.json` via existing `ProjectService`.
- **Schema (`contracts/workflow.schema.json`, `schemaVersion: 1`)**:
  - Top-level: `schemaVersion` (`1`), `id`, `name`, `nodes`, `edges`, `variables` (optional typed declarations).
  - Node: `id`, `type` (`trigger`, `document`, `selection`, `shape`, `export`, `condition`, `loop`, `subworkflow`, `script`), `label`, `position` (`x`, `y`), `config` (typed per node type).
  - Edge: `id`, `from`, `fromPort`, `to`, `toPort`.
- **Validation rules (Rust-authoritative)**:
  - Max document size: **1 MiB**; max nodes: **256**; max edges: **512**.
  - Unique node and edge IDs; valid `from`/`to` node and port references; port type compatibility.
  - Acyclic graph enforcement (`DAG`): arbitrary back-edges are **rejected**. Iteration is permitted **only** via explicit `loop` nodes with a mandatory bounded `maxIterations` (`1..=1000`).
  - `subworkflow` nesting depth capped at **8**; recursive self-references rejected.
  - `script` nodes are **disabled/rejected in offline simulation** unless separately capability-gated.
- **Bounded Interpreter (`crates/workflow-engine`)**:
  - Pure Rust crate with zero Tauri/COM dependencies.
  - Executes against a deterministic `SimulationContext` (mock CorelDRAW document/selection/shape state) with a hard step limit (**10,000 steps**), `CancellationToken`, and redacted per-node input/output trace summaries.
  - No automatic retry of uncertain mutations; any simulated failure halts execution cleanly and reports the failing node ID.

### E. Typed action recording

- Declarative `RecordedAction` IR (`actionType`, `targetKind`, `parameters`, `timestampMs`, `provenance: "mock" | "native"`).
- Normalizes typed actions into workflow nodes (`document`, `selection`, `shape`, `export`).
- Unsupported actions produce explicit `unsupported` entries rather than silent drops.
- Native CorelDRAW recording (`MVX-0041`) remains out of scope for Phase 4; Phase 4 delivers the offline/mock recording model and workflow conversion only.

## 3. Architecture impact assessment

| Layer | Impact | Details |
|---|---|---|
| Frontend (`apps/studio/src/`) | Medium–High | New Activity Bar views (`Forms`, `Workflows`), `form-designer/` & `workflow-designer/` React modules, undo/redo command stack, Property Inspector, Preview renderer, custom editor tabs integrated with existing `ModelRegistry` / editor groups. |
| Rust (`crates/`) | Medium | New `crates/workflow-engine` (graph validator + deterministic bounded interpreter); new `crates/workbench/src/forms.rs` & `workflows.rs` (IR validation, resource limits, event-binding resolution); reuses `ProjectService` & `WorkspaceIndex`. |
| Shared contracts (`contracts/`, `packages/protocol/`) | Medium | Extend `contracts/form.schema.json` & `contracts/workflow.schema.json`; add `tools/codegen/visual.mjs` generating TS/Rust/C# types + `pnpm lint` drift checks + golden fixtures. |
| Database (`migrations/`) | None (Milestone 1) | Existing `projects`, `editor_sessions`, `workbench_layout`, `editor_recovery_buffers` already support `.form.json` and `.workflow.json` files. A `0007_visual_workflows.sql` migration for persisted run history is deferred until post-simulation approval. |
| Dependencies | None proposed | Zero new npm or Cargo dependencies for Milestone 1 (React 19 + SVG/HTML + Rust `serde`/`serde_json` cover all requirements). |
| Tauri ACL (`capabilities/main.json`) | Unchanged (29) during planning | File read/save reuses existing `workbench_read_document` & `workbench_save_document`. Proposed read-only/simulation commands (`form_validate`, `form_resolve_events`, `workflow_validate`, `workflow_simulate`) remain **inactive** until a separate permission-diff gate is approved. |

## 4. Security and threat model

| Threat | Mitigation / Validation Boundary |
|---|---|
| Malformed / oversized form or workflow JSON | Rust `serde_json` strict parsing (`deny_unknown_fields` on typed envelopes) + 1 MiB byte cap + 256 control/node cap + depth 8 cap before AST/graph construction. |
| Duplicate IDs / dangling edges / cyclic graphs | Rust structural validator rejects duplicate IDs, dangling port refs, and non-`loop` cycles fail-closed. |
| Infinite loops / resource exhaustion | `loop` nodes require `1 <= maxIterations <= 1000`; interpreter enforces hard 10,000-step cap and `CancellationToken`. |
| HTML / script injection in Form Preview | Preview renders allowlisted React components only; all text is React-escaped; no `innerHTML`, `<script>`, `unsafe-eval`, or remote URLs; CSP unchanged. |
| Unsafe `image` asset references | `image` control deferred; when enabled, must pass `ProjectService` workspace-relative containment (no `..`, no UNC/absolute paths, no `http:`/`data:`/`javascript:`). |
| Untrusted event bindings / unauthorized execution | Event handlers are static strings only; preview never executes VBA; `script` workflow nodes disabled offline; native execution remains gated behind Phase 5 qualification. |
| Path traversal / stale mutations / recovery conflicts | All persistence uses existing `ProjectService` ([ADR-035](adr/ADR-035.md) handle-relative commits, reparse refusal, `mvxrev-` revision tokens, recovery buffers). |

## 5. Sequenced task breakdown

| ID | Task | Dependencies | Scope & Expected Modules | Acceptance & Security Tests | Approval Gate |
|---|---|---|---|---|---|
| **T4-01** | Form & Workflow IR schemas, codegen, and fixtures | None | `contracts/form.schema.json`, `contracts/workflow.schema.json`, `tools/codegen/visual.mjs`, `packages/protocol`, `crates/protocol`, `MacroVix.Protocol` | Drift checks in `pnpm lint`; round-trip & malformed-input fixtures in TS/Rust/C# | Plan approval |
| **T4-02** | Rust Form IR validator & workbench persistence | T4-01 | `crates/workbench/src/forms.rs` | Unique IDs/names, bounds, depth ≤ 8, count ≤ 256, 1 MiB cap, `ProjectService` round-trip | Plan approval |
| **T4-03** | Visual Form Designer canvas, toolbox, selection, resize, undo/redo | T4-01, T4-02 | `apps/studio/src/form-designer/` | Component tests: insert, multi-select, drag, resize, snap-to-grid, undo/redo, copy/paste | Plan approval |
| **T4-04** | Property Inspector, hierarchy, z-order, tab order, accessibility | T4-03 | `apps/studio/src/form-designer/inspector.tsx`, `outline.tsx` | Typed property validation, reset-to-default, multi-select, keyboard nudge/Tab order | Plan approval |
| **T4-05** | Isolated Form Preview & typed event binding | T4-02, T4-04 | `apps/studio/src/form-designer/preview.tsx`, `crates/workbench/src/forms.rs` | Zero CSP violations, XSS/script-injection rejection, static VBA `WorkspaceIndex` resolution | Plan approval |
| **T4-06** | Rust Workflow IR validator & `crates/workflow-engine` | T4-01 | `crates/workflow-engine/src/{lib,validator}.rs` | Cycle rejection, port-type check, `loop` bound (`1..=1000`), `subworkflow` depth ≤ 8 | Plan approval |
| **T4-07** | Visual Workflow Graph Designer | T4-06 | `apps/studio/src/workflow-designer/` | Node/edge add/delete, port connection, config inspector, undo/redo, dirty state | Plan approval |
| **T4-08** | Bounded Workflow Interpreter (mock simulation & traces) | T4-06, T4-07 | `crates/workflow-engine/src/interpreter.rs`, mock context | Deterministic traces, 10,000-step cap, cancellation, redacted I/O, no retry on failure | Plan approval |
| **T4-09** | Typed Action Recording model & normalization | T4-06 | `crates/workflow-engine/src/recorder.rs`, UI mock recorder panel | Typed action capture, normalization to workflow nodes, unsupported action reporting | Plan approval |
| **T4-10** | Proposed Tauri commands & permission-diff gate | T4-02, T4-05, T4-08 | `apps/studio/src-tauri/src/visual_commands.rs`, `capabilities/main.json` | Exact ACL test, main-window-only, trust/workspace gate, negative auth/malformed tests | **Separate ACL approval** |
| **T4-11** | Real-window desktop acceptance extension | T4-01..T4-10 | `apps/studio/e2e/desktop-workbench.mjs` (or `visual-acceptance.mjs`) | Real WebView2 window: form create/edit/preview/save, workflow create/validate/simulate | Plan approval |
| **T4-12** | Full regression, fresh-clone verification & exit review | T4-11 | `scripts/verify.ps1`, `docs/PHASE_04_EXIT_REVIEW.md` | Full `verify.ps1` exit 0, Phase 0–3 regressions preserved, fresh-clone clean PASS | Exit review |

**Critical path**: `T4-01` → `T4-02` → `T4-03` → `T4-04` → `T4-05` → `T4-10` → `T4-11` → `T4-12`.
**Independent parallel workstreams** (after `T4-01` lands):
- Stream A (Forms): `T4-02` → `T4-03` → `T4-04` → `T4-05`.
- Stream B (Workflows): `T4-06` → `T4-07` → `T4-08` & `T4-09`.

## 6. Verification and acceptance strategy

- **Contract & Schema**: `pnpm lint` codegen drift checks, TS/Rust/C# golden & malformed fixtures.
- **Rust unit & security**: `cargo test --locked --workspace` covering `crates/workbench` (forms/workflows), `crates/workflow-engine` (validator/interpreter/recorder), and `apps/studio/src-tauri` (ACL parity, authorization, resource limits).
- **Frontend unit**: `pnpm --filter @macrovix/studio test` covering designer state, undo/redo, property validation, preview isolation, and graph editing.
- **Real-window acceptance**: Playwright-over-WebView2 driving `macrovix-studio.exe` on a disposable registered project (zero CorelDRAW activation, zero VBA execution).
- **Preserved regressions**: Phase 0 (141/141), Phase 1 IPC/security, Phase 2 workbench (38+), Phase 3 language/metadata/Git (71 + 6 + 19), and `scripts/verify.ps1` + fresh-clone verification.

## 7. Explicit operator approval gates

1. **Gate 1 (Current)**: Approve this Phase 4 implementation plan (`T4-01`..`T4-09` offline/pure-library scope).
2. **Gate 2 (Before `T4-10`)**: Separate incremental permission-diff approval to add `form_validate`, `form_resolve_events`, `workflow_validate`, `workflow_simulate` to `apps/studio/src-tauri/capabilities/main.json` (expanding ACL from 29 → 33, main window only).
3. **Gate 3 (Optional/Deferred)**: Any new dependency, SQLite migration (`0007_visual_workflows.sql`), `image` control asset support, or native CorelDRAW/UserForm qualification (`MVX-0039`).
