# Phase 4 — Exit review

Status: **FINAL — Phase 4 COMPLETE** (accepted 2026-12-02, [ADR-040](adr/ADR-040.md));
**GO FOR PHASE 5 PLANNING.** Phase 5 implementation has not started.

Final qualified Phase 4 commit: `cc33d9b7280da4078c0743b985a443c7c901739b`.

## Scope delivered (`T4-01`..`T4-12`)

- **Form IR v1 & Workflow IR v1**: Reconciled `contracts/form.schema.json` and `contracts/workflow.schema.json` (`schemaVersion: 1`) + `contracts/visual.schema.json` (`x-protocol: 1.0`, 28 `x-types`) + `tools/codegen/visual.mjs` generating TS/Rust/C# types with `pnpm lint` drift checks.
- **Supported controls & workflow nodes**:
  - Form controls (11 Milestone 1): `label`, `textInput`, `multilineInput`, `button`, `checkbox`, `radioButton`, `comboBox`, `listBox`, `numericInput`, `groupBox`, `panel`. Deferred (`FORM_CONTROL_UNSUPPORTED` warning): `slider`, `progressIndicator`, `tabs`, `image`.
  - Workflow nodes (9): `trigger`, `document`, `selection`, `shape`, `export`, `condition`, `loop` (`maxIterations: 1..=1000`), `subworkflow`, `script` (**disabled in offline simulation**).
- **Designer & Preview**: React Form Designer (toolbox, canvas, single/multi-select, resize, 8 px grid snap, align, Property Inspector with reset-to-default, hierarchy/z-order/tab-order, keyboard nudge/undo/redo) and **allowlisted React component Preview inside the existing application WebView** (not a separate OS process or independent WebView context; zero `innerHTML`, zero `<script>`, zero `eval`, CSP unchanged).
- **Static event resolution**: `form_resolve_events` statically resolves `vba:` and `workflow:` handler references against Phase 3 `WorkspaceIndex` without modifying VBA source or executing VBA.
- **Workflow engine & simulation**: Pure-Rust `crates/workflow-engine` (zero Tauri/COM deps) with DAG cycle rejection, port-type checks, bounded `loop` (`1..=1000`), `10,000`-step cap, `500`-entry trace cap, cooperative `AtomicBool` cancellation, no automatic retry on failure, and typed action recording normalization.
- **Persistence & ACL**: Reuses Phase 2 `ProjectService` ([ADR-035](adr/ADR-035.md), `mvxrev-` revision tokens, recovery buffers). Exact `main`-window ACL expanded **29 → 33** (`form_validate`, `form_resolve_events`, `workflow_validate`, `workflow_simulate`).

## Resource limits enforced

- Document size: **1 MiB** (`1,048,576` bytes); Controls per form: **256**; Form hierarchy depth: **8**.
- Workflow nodes: **256**; Edges: **512**; Variables: **128** (aggregate **64 KiB** memory cap).
- Loop iterations: **1..=1,000**; Aggregate interpreter steps: **10,000**; Trace entries: **500**; Undo history: **100** snapshots / **4 MiB** aggregate budget.

## Verification & acceptance evidence

- **Real-window acceptance**: `visual-acceptance.mjs` **11/11 PASS** (screenshots `docs/evidence/phase-04/form-designer.png`, `workflow-designer.png`); preserved baselines: `desktop-workbench.mjs` **71/71**, `git-inspection-acceptance.mjs` **6/6**, `git-mutation-acceptance.mjs` **19/19**, `desktop-ui.mjs` PASS, `desktop-mock.mjs` PASS.
- **Contracts & Frontend**: `Test-Phase04Contracts.ps1` PASS, `pnpm lint` PASS, `pnpm typecheck` PASS, `pnpm test` (`@macrovix/protocol` 13/13, `@macrovix/studio` 42/42) PASS, `MacroVix.Protocol.Tests` PASS (`dotnet build -warnaserror` 0 warnings).
- **Rust workspace**: `cargo fmt --all --check` PASS, `cargo clippy --locked --workspace --all-targets -- -D warnings` PASS, `cargo test --locked --workspace` PASS (`database` 5, `ipc-client` 1+11 ignored [10/10 via `--ignored`], `platform-core` 14, `protocol` 6, `security` 4, `vba-language` 56, `workbench` 155+1 ignored, `workflow-engine` 6), `cargo test --locked -p macrovix-studio` **30/30 PASS**.
- **Operator-executed interactive T4-12 qualification (`cc33d9b7280da4078c0743b985a443c7c901739b`, PowerShell 7.7.0)**:
  - `scripts/desktop-smoke.ps1`: **PASS** (`Window title: MacroVix Studio`, `PID: 22784`, `Window rectangle: 976x689 at 182,182`, `exit-code=0`, `exited=True`, `PASS desktop smoke: window startup, evidence capture and clean shutdown`).
  - `pwsh -NoProfile -File scripts/verify.ps1`: **exit 0** (supply-chain policy, `@macrovix/protocol` 13/13, `@macrovix/studio` 42/42, Phase 1/4 schema fixtures, C# fixtures & `.NET` build, `desktop-ui.mjs`, `desktop-mock.mjs`, Rust fmt/clippy/workspace tests, cross-process IPC 10 passed / 0 failed / 2 filtered out).
  - `pwsh -NoProfile -File scripts/clean-checkout-verify.ps1 -Commit cc33d9b7280da4078c0743b985a443c7c901739b`: **exit 0** (`PASS clean-checkout verification: commit cc33d9b7280da4078c0743b985a443c7c901739b, doctor + full pipeline exit 0, tree clean`).
- **Environment note (Antigravity background shell)**: Controlled comparison showed both Phase 3 (`72d758c`) and Phase 4 (`69036ff`) fail `scripts/desktop-smoke.ps1` inside Antigravity's background PowerShell execution context (`MainWindowTitle=''`), while interactive Windows desktop PowerShell passes cleanly. Future desktop-smoke qualification runs must be executed in an interactive Windows desktop session.
- **Post-review Rust hardening**: `workbench_save_document` now enforces Rust Form/Workflow IR validation on `.form.json` / `.workflow.json` saves (`visual_documents_cannot_bypass_validation_on_save` PASS); `workflow_simulate` enforces a bounded 2-slot `SIMULATION_SEMAPHORE` (`macrovix-studio` **31/31 PASS**).

## Native exclusions & deferred items

- No CorelDRAW activation, no VBA execution, no GMS modifications, no automatic `.frm`/`.frx` rewriting (`MVX-0039`), no native macro recording (`MVX-0041`), no new external dependencies, no SQLite migrations (`0007` deferred).

## Recommendation

Phase 4 exit criteria are met within the approved standalone visual-automation scope. **GO** for closing Phase 4 ([ADR-040](adr/ADR-040.md)) and beginning **Phase 5 planning** (not implementation).
