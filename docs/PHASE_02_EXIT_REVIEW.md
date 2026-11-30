# Phase 2 — Exit review

Status: DRAFT — Phase 2 IN PROGRESS. This review is prepared for operator
acceptance once the remaining items below are closed. No CorelDRAW activation,
no VBA execution, no laboratory GMS modification occurred during Phase 2.

## What is complete

- **T2-01 Contracts** — 25 typed definitions; TS/Rust/C# generation with drift
  checks; 58 golden fixtures pass identically in three languages.
- **T2-02 Migration `0003_workbench`** — SHA-256 GLOB, integrity CHECKs, BOM/
  encoding consistency, FK CASCADE; 15 isolated-DB tests.
- **T2-03 Project & workspace services** — strict manifests, template starter,
  containment-resolving paths, paired FRM/FRX operations with a fail-closed
  reference-integrity guard; SQLite persistence (registration, bounded recent
  history, validated session/layout snapshots, refusing recovery quotas,
  workspace preferences via additive migration 0004); typed Tauri commands
  with dual-gated authorization. Migrations 0004/0005 verified transactionally
  (records unchanged, no new write authorization created by migration, FKs and
  indexes preserved, invalid scopes still rejected, rollback + handle release,
  upgrade and reopen proven).
- **T2-04 Secure filesystem** — [ADR-035](adr/ADR-035.md): pinned root and
  ancestor identities, pinned mutation targets (restrictive sharing denies
  external write/delete while held), reparse-point refusal, hard-link policy,
  SHA-256 53-bit revision tokens (JS-safe JSON transport), handle-relative
  commits with fail-if-exists semantics, marker-verified interrupted-
  replacement recovery with explicit restore/discard.
- **T2-05/T2-06 Workbench shell and Monaco** — activity bar, explorer,
  tabs, resizable panels, themes, keyboard shortcuts; Monaco 0.58.0 with a
  locally bundled worker, model registry, VBA language and theme
  synchronization; **verified in the real production window** with committed
  evidence screenshots (`docs/evidence/phase-02/`).
- **T2-07/T2-08/T2-09/T2-10/T2-11 (partial)** — new-file creation, bounded
  workspace search, conflict presentation, editor-session and layout
  persistence with startup restore across a real restart, Offline/mock
  status distinction, and the 21-check real-window acceptance workflow
  (`apps/studio/e2e/desktop-workbench.mjs`) driving the approved 19-step
  operator workflow through the actual application.

## Verification snapshot

- Workbench crate: 47 unit + 15 migration + 6 store tests (48 service + 3
  migration-0005 + 6 store in the lib test run; 68 total in the crate).
- Studio crate: 13 Rust tests (navigation guard, CSP/bundle minimization,
  exact-allowlist grants, per-command grants, redaction, authorization gates,
  trust gate, capability capping).
- Real-window acceptance: 21/21 checks, exit 0, two consecutive runs.
- Full pipeline: `scripts/verify.ps1` — recorded in
  [PHASE_02_EVIDENCE.md](PHASE_02_EVIDENCE.md).

## Remaining items (not marked complete)

1. **CSP `style-src` decision (operator gate)** — Monaco injects four inline
   style blocks that the current CSP blocks; the hash-pinned proposal is in
   [PHASE_02_PERMISSION_DIFF.md](PHASE_02_PERMISSION_DIFF.md) and has NOT been
   applied. Editing and saving work without it.
2. **Editor groups/split editors, command palette, menus and context menus,
   focus management audit** (T2-05 remainder).
3. **Encoding-aware save UI, explicit external-conflict compare/merge,
   FRM/FRX import/export dialogs** (T2-07 remainder).
4. **Cursor/selection/scroll restoration, recovery-buffer restore/compare/
   discard UI** (T2-08 remainder).
5. **Command registry, palette, menus, controlled replacement with preview**
   (T2-09 remainder).
6. **Qualified read-only native connection state UI** (T2-10 remainder; the
   qualified handshake exists from Phase 1 — [ADR-033](adr/ADR-033.md)).
7. **Clean-checkout verification** (T2-12) after the remaining slices.

## Constraints honored

No CorelDRAW activation, no VBA execution, no laboratory GMS modification, no
VittixDBGridController changes, no security-control weakening, no wildcard or
plugin permissions, no force pushes. Recovery data and private workspaces stay
out of Git; routine smoke artifacts are ignored.
