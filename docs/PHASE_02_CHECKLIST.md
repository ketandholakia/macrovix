# Phase 2 — Core IDE checklist

**Status: PLANNING.** Implementation is not yet authorized. Acceptance criteria are in the [Phase 2 plan](PHASE_02_PLAN.md); record actual commands and results in the [evidence log](PHASE_02_EVIDENCE.md).

- [x] T2-01 Workbench contracts: deterministic schema + cross-language fixtures. **Complete**: `contracts/workbench.schema.json` (25 typed definitions), `tools/codegen/workbench.mjs` emitting TS/Rust/C# with fmt-stable drift checking; 57 golden fixtures pass identically in Node tests, Rust and C#; PowerShell schema coverage extended.
- [x] T2-02 Database migration `0003_workbench` — **COMPLETE and integrated**: the final migration includes SHA-256 GLOB `[0-9a-f]*[0-9a-f]` + `NOT GLOB '*[^0-9a-f]*'` (exactly 64 lowercase hex), new-document/existing-document consistency CHECK (`is_new_document=1 → revision=0 AND hash=zeros; is_new_document=0 → hash≠zeros`), BOM/encoding consistency CHECK (`has_bom=1 ⟺ encoding='utf-8-bom'`), FK CASCADE to workspaces/projects, unique manifest per workspace, unique recent entry per project, one session snapshot per project, one buffer per (project,buffer_id), JSON validity. **15 migration tests** on isolated DBs prove table creation, preservation, FK/unique/JSON/CHECK/GLOB enforcement, cascade semantics, reopen persistence and file release. Documented SQLite behavior: the bundled SQLite 3.54.1 does not enforce STRICT type rejection for integers into TEXT columns — expected lossless type coercion, not a build defect.
- [ ] T2-03 Project & workspace services — **core complete** in `crates/workbench` (create/open/validate with schema-version refusal, strict manifest parsing, template starter, containment-resolving paths, rename/delete/list/read), 9 unit tests passing; SQLite persistence wiring and Tauri commands remain.
- [x] T2-04 Secure filesystem: containment with symlinked-parent canonicalization, backslash/drive/UNC/stream/traversal refusal, atomic saves with failure cleanup, encoding preservation, rename/move/delete guards, **SHA-256 content-based revision conflict detection** (3 tests: conflict preserves disk content, caller re-reads and re-saves, revision detects content change including same-size and restored-timestamp scenarios). Remaining: handle-based identity verification for race-resistant containment throughout the actual operation.
- [ ] T2-05 Workbench shell: activity bar, explorer, tabs, splits, panels, palette, menus, shortcuts, themes, layout persistence, accessibility.
- [x] T2-06 Monaco 0.58.0 dependency: installed with zero-advisory audit, lockfile passes supply-chain. **Editor integration** (local ESM assets, workers, model lifecycle, dirty tracking, VBA config) remains.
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
