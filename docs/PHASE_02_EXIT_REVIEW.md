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

1. **Editor groups and split editors** (T2-05 remainder): multiple groups, horizontal/vertical splits, moving documents between groups, shared models across groups, group-aware session persistence. Single-group tabbed editing, safe dirty-tab closure, resizable panels and persistent panel dimensions are complete.
2. **Encoding-aware save UI** (T2-07 remainder): explicit encoding selection for legacy windows-1252 sources, lossy-conversion refusal, BOM/line-ending-aware saving. Verbatim byte round-trips and metadata reporting are complete at the service level; the UI always edits/saves UTF-8 text today.
3. **Conflict comparison interface** (T2-07 remainder): side-by-side editor-vs-disk compare with explicit reload/keep/merge actions. Conflict DETECTION with redacted presentation and on-disk preservation is complete and verified; the resolved save already re-enters the authoritative revision checks.
4. **Controlled workspace replacement** (T2-09 remainder): preview, per-file revision validation and explicit confirmation over selected search results. The underlying authorized per-file save with revision verification exists; the aggregated UI does not.
5. **Recovery-buffer restore/compare/discard UI** (T2-08 remainder): the refusing persistence layer, explicit discard API and fingerprint-consistency checks are complete; the presentation surface is not.
6. **Live qualified read-only native connection state** (T2-10 remainder): the recorded-evidence representation is complete; the live state is gated on an operator-issued native grant and was never established during Phase 2 verification.
7. **CSP `style-src` for Monaco — BLOCKED** (reported in [PHASE_02_PERMISSION_DIFF.md](PHASE_02_PERMISSION_DIFF.md) §6): Monaco's inline `style` attributes are layout-dependent and non-deterministic (11 distinct hashes over 57 messages in one session), so the approved four-hash allowance cannot cover them without `unsafe-inline` or an unbounded dynamic-style grant. CSP unchanged.

## Constraints honored

No CorelDRAW activation, no VBA execution, no laboratory GMS modification, no
VittixDBGridController changes, no security-control weakening, no wildcard or
plugin permissions, no force pushes. Recovery data and private workspaces stay
out of Git; routine smoke artifacts are ignored.
