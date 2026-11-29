# Phase 2 — Core IDE checklist

**Status: PLANNING.** Implementation is not yet authorized. Acceptance criteria are in the [Phase 2 plan](PHASE_02_PLAN.md); record actual commands and results in the [evidence log](PHASE_02_EVIDENCE.md).

- [x] T2-01 Workbench contracts: deterministic schema + cross-language fixtures. **Complete**: `contracts/workbench.schema.json` (25 typed definitions), `tools/codegen/workbench.mjs` emitting TS/Rust/C# with fmt-stable drift checking; 57 golden fixtures pass identically in Node tests, Rust and C#; PowerShell schema coverage extended.
- [ ] T2-02 Database migration `0003_workbench` — **proposed, awaiting operator approval** of `docs/proposed-0003_workbench.sql` before integration into `migrations/`.
- [ ] T2-03 Project & workspace services — **core complete** in `crates/workbench` (create/open/validate with schema-version refusal, strict manifest parsing, template starter, containment-resolving paths, rename/delete/list/read), 9 unit tests passing; SQLite persistence wiring and Tauri commands remain.
- [x] T2-04 Secure filesystem core: containment with symlinked-parent canonicalization, backslash/drive/UNC/stream/traversal refusal, atomic saves with failure cleanup, encoding preservation (BOM/CRLF reported, never transformed), rename/move/delete guards. Remaining: race-resistant handle-based verification and conflict-detection revision counters.
- [ ] T2-05 Workbench shell: activity bar, explorer, tabs, splits, panels, palette, menus, shortcuts, themes, layout persistence, accessibility.
- [ ] T2-06 Monaco 0.58.0 integration: local assets, workers, CSP compatibility, model lifecycle, dirty tracking, basic VBA config.
- [ ] T2-07 File & document management UI with confirmations and external-conflict resolution.
- [ ] T2-08 Editor session persistence: tab/cursor/scroll restoration, unsaved buffer recovery, conflict resolution.
- [ ] T2-09 Command registry, palette, menus, shortcuts, workspace search, controlled replace.
- [ ] T2-10 Native integration boundary: five connection states within the qualified read-only scope.
- [ ] T2-11 Desktop test suite (real UI) plus preservation of Phase 0/Phase 1 regression suites.
- [ ] T2-12 Closure evidence, docs and ADR updates; final verification in dev tree and clean checkout.

## Planning-stage deliverables

- [x] Read the Phase 2 prompt and authoritative specifications against the implemented Phase 1 source.
- [x] Dependency-ordered plan with IDs, acceptance criteria, security requirements, schema changes, risks and deferrals.
- [x] Monaco availability, license and release-age verification (`0.58.0`, MIT, published 2026-11-23).
- [ ] Operator approval of the plan, the Monaco pin, the capability-file diff, any CSP change and the migration content.
