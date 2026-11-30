# Phase 2 — Exit review

Status: FINAL - Phase 2 COMPLETE (closed 2026-11-30, [ADR-036](adr/ADR-036.md)). All mandatory acceptance criteria are reconciled below; the four accepted limitations are tracked in the backlog (MVX-0055..0058). No CorelDRAW activation, no VBA execution and no laboratory GMS modification occurred during Phase 2.

## What is complete

- **T2-01 Contracts** — 27 typed definitions (including `EditorPosition`,
  `EditorGroup`, `EditorViewState` and the string revision token); TS/Rust/C#
  generation with drift checks; golden fixtures pass identically in three
  languages.
- **T2-02 Migrations 0003–0006** — SHA-256 GLOB, integrity CHECKs, workspace
  preferences (0004), `workbench_write` grant scope (0005), opaque revision
  tokens (0006); all verified transactionally on isolated databases.
- **T2-03 Project & workspace services** — strict manifests, template starter,
  containment-resolving paths, paired FRM/FRX operations, SQLite persistence,
  typed Tauri commands with dual-gated authorization.
- **T2-04 Secure filesystem** — [ADR-035](adr/ADR-035.md) handle-based
  containment, pinned identities, revision tokens, transaction recovery.
- **T2-05/T2-06 Workbench + Monaco** — editor groups with split right/down,
  close group, move-to-next-group, **shared models across groups**, per-group
  view-state (scroll) persistence, command palette, application menus, context
  menus, themes, keyboard shortcuts — all real-window verified.
- **T2-07 File & document UI** — **encoding-aware editing** (windows-1252
  verified against real legacy bytes in the production window;
  unrepresentable-character refusal proven with the file unchanged), conflict
  diff view with reload/resolve/save-as-copy, FRM/FRX workflows.
- **T2-08 Session & recovery** — session/cursor/selection/scroll/group
  persistence across restart; **recovery restore/compare/discard UI** with
  disk-changed classification.
- **T2-09 Commands & search** — registry, palette (word-wise search),
  menus, context menus, bounded search, **controlled replacement** (per-file
  revision validation, binary exclusion, per-file outcome reporting).
- **T2-10 Native status** — four-state representation with recorded-evidence
  distinction; no CorelDRAW activation.
- **T2-11/T2-12 Verification** — **32/32 real-window acceptance checks**, full
  pipeline exit 0, clean-checkout verification PASS.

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
  clone of commit `49de4b3ec82798cdfae5dff2e618060cf39da834` (the final code
  commit; later commits are documentation only) into a temporary directory,
  doctor PASS, complete pipeline exit 0 (frontend protocol 9/9 + studio vitest
  22/22, PowerShell fixtures PASS, locked .NET build 0 warnings + C# fixtures
  PASS, three desktop smokes PASS, workspace tests database 5 / ipc-client 10
  live + 1 evidence / platform-core 14 / protocol 5 / security 4 / studio 13 /
  workbench 52), and **no unexpected tracked modifications** after
  verification (`CLEAN_CHECKOUT_EXIT=0`). Final HEAD:
  `1f2fb61db6f8a5621cd76ea2afd2e25b75e26264`.

## Remaining items (not marked complete)

1. **CSP `style-src-elem`/`style-src-attr` decision (operator gate)** — the
   SecurityPolicyViolationEvent investigation traced every violation to
   first-party bundled code (`assets/index-*.js` — Monaco inside our own
   bundle; both the style-element and style-attribute directives are involved;
   112 live inline style attributes, mostly the Monaco editor surface). The
   CSP is unchanged pending the operator decision documented in
   [PHASE_02_PERMISSION_DIFF.md](PHASE_02_PERMISSION_DIFF.md) §6; editing and
   saving work without it.
2. **Editor group drag-resize handles** — groups render side-by-side/below
   with equal flex basis; drag-to-resize is not implemented (splits, close,
   move, shared models and persistent arrangement are).
3. **Live qualified read-only native connection state** — gated on an
   operator-issued native grant and intentionally never established during
   Phase 2 verification.
4. **Recovery buffers record the encoding at snapshot time; restore renders
   recovered content as UTF-8** — recorded limitation for buffers snapshotted
   before an explicit encoding change.

## Constraints honored

No CorelDRAW activation, no VBA execution, no laboratory GMS modification, no
VittixDBGridController changes, no security-control weakening, no wildcard or
plugin permissions, no force pushes. Recovery data and private workspaces stay
out of Git; routine smoke artifacts are ignored.
