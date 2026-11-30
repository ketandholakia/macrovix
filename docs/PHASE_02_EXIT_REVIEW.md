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

- Workbench crate: **52 service + 18 migration (incl. 0005/0006) + 6 store
  tests = 76** in the lib run, all passing; 11 of the migration/authorization
  IPC tests remain operator-gated by design.
- Studio crate: **13** Rust tests (navigation guard, CSP/bundle minimization,
  exact-allowlist grants, per-command grants, redaction, authorization gates,
  trust gate, capability capping).
- Frontend: protocol **9/9** node tests, studio **17/17** vitest tests
  (mock adapter, language mapping, command registry 6 groups, native status).
- Real-window acceptance: **24/24 checks**, exit 0 (twice consecutive).
- Full pipeline: `scripts/verify.ps1` exit 0 (2026-11-30, commit `9affcbc`
  and re-verified at `5420a1a` through the final stage) — doctor, frozen
  install, supply-chain, drift checks, typecheck, frontend tests, Vite build
  (×2), PowerShell fixtures, locked .NET build 0 warnings + C# fixtures,
  production Tauri build, three desktop smokes, fmt/clippy `-D warnings`,
  workspace tests, 10 live cross-process IPC fail-closed tests.
- Clean checkout: **`scripts/clean-checkout-verify.ps1` PASS (exit 0)** — fresh
  clone of commit `5420a1ab1feec90ea196c79ffcca6895605142e7` into a temporary
  directory, doctor PASS, complete pipeline exit 0 (frontend 9+17, C# fixtures,
  three desktop smokes, workspace tests as above, 10 live cross-process IPC
  tests), and **no unexpected tracked modifications** after verification
  (`CLEAN_CHECKOUT_EXIT=0`).

## Remaining items (not marked complete)

1. **CSP `style-src-elem`/`style-src-attr` decision (operator gate)** — the
   SecurityPolicyViolationEvent investigation (section 8 of the final report)
   traced every violation to first-party bundled code (`style-src-elem` and
   `style-src-attr`, both from `assets/index-*.js` — Monaco inside our own
   bundle; 58 violations over a full editing session, 112 live inline style
   attributes of which the Monaco editor surface owns the majority). The CSP
   is unchanged pending the operator decision on the narrowly scoped
   `style-src-attr` allowance; editing and saving work without it.
2. **Editor group resizing by drag** — groups render side-by-side/below with
   equal flex basis; drag-to-resize handles are not implemented (splits,
   close-group, move-to-next-group, shared models and group persistence are).
3. **Per-document encoding metadata for recovery buffers created before an
   encoding change** — recovery records store the encoding at snapshot time;
   restore uses UTF-8 for recovered content (recorded limitation).
4. **Live qualified read-only native connection state** — gated on an
   operator-issued native grant and intentionally never established during
   Phase 2 verification.

## Constraints honored

No CorelDRAW activation, no VBA execution, no laboratory GMS modification, no
VittixDBGridController changes, no security-control weakening, no wildcard or
plugin permissions, no force pushes. Recovery data and private workspaces stay
out of Git; routine smoke artifacts are ignored.
