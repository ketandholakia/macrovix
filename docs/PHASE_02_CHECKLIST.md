# Phase 2 — Core IDE checklist

**Status: PLANNING.** Implementation is not yet authorized. Acceptance criteria are in the [Phase 2 plan](PHASE_02_PLAN.md); record actual commands and results in the [evidence log](PHASE_02_EVIDENCE.md).

- [ ] T2-01 Workbench contracts: deterministic schema + cross-language fixtures.
- [ ] T2-02 Database migration `0003_workbench` with rollback/file-release proofs.
- [ ] T2-03 Project & workspace services behind the trust gate.
- [ ] T2-04 Secure file system: containment, reparse/reserved-name refusal, atomic save, crash recovery.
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
