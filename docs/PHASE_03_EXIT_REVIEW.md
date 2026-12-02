# Phase 3 — Exit review

Status: **FINAL — Phase 3 COMPLETE** (accepted 2026-12-02, [ADR-039](adr/ADR-039.md));
**GO FOR PHASE 4 PLANNING.** Phase 4 implementation has not started.

Accepted checkpoints:
- `72d758cef2f519061fbd9ee0cc674596dcebcf71` (`72d758c`) — Authorized local Git mutations.
- `66b48617db7b95315db92869d39f32e947fe99cb` (`66b4861`) — Phase 3 exit recommendation and closure evidence.

Handover reconciliation (2026-12-02, Google Antigravity):
- Verified clean repository on `main` at `66b48617db7b95315db92869d39f32e947fe99cb`, synchronized with `origin/main` (`https://github.com/ketandholakia/macrovix.git`).
- Verified exact 29-entry `main`-window-only permission allowlist in `apps/studio/src-tauri/capabilities/main.json`.
- Independently executed `pwsh -NoProfile -File scripts/doctor.ps1` (exit 0: Node v26.13.1, pnpm 12.23.0, .NET 10.0.404, rustc/cargo 1.100.1, Build Tools 17.14.37906.3, SDK 10.0.26100.0, WebView2 158.0.4370.45). All test counts below are preserved historical acceptance evidence from checkpoints `72d758c` and `66b4861`.

## Scope delivered

- T3-01..T3-07: bounded VBA language contracts, lexer/parser and recovery,
  version-aware diagnostics, completion/hover/signature help, workspace index,
  navigation and real-window integration.
- T3-08..T3-09: static, provenance-labelled metadata and API browser/inspector
  within the approved local-only distribution scope. Native/live COM
  inspection remains unavailable. Production API metadata remains local-only.
- T3-10: report-only rename impact; no source rewrite or automatic rename.
- T3-11: contained read-only Git status/diff.
- T3-12: explicitly authorized local Git staging and commit with exact
  main-window ACL of 29 permissions, live trust/grant checks, fixed pinned Git
  process policy, no push, and fail-closed stale/recovery handling.
- T3-13: production real-window acceptance and preservation of Phase 0–2
  regressions.
- T3-14: final docs/ADR and fresh-clone verification.

## Acceptance and verification

- Git mutation acceptance: **19/19** in a disposable production Tauri window.
- Git inspection acceptance: **6/6**, preserving source, index and refs.
- Extended `desktop-workbench.mjs`: **71 checks passed**.
- `scripts/verify.ps1`: exit **0** in the source checkout and a fresh clone of
  commit `72d758cef2f519061fbd9ee0cc674596dcebcf71`.
- Fresh-clone Rust suites: Studio **29/29**, workbench **151 passed / 0 failed /
  1 ignored**, IPC mock **10 passed / 2 filtered**; all other configured checks
  passed. Frontend: Studio **38/38**, protocol **9/9**.
- Fresh clone started and ended with an empty `git status --porcelain`.
- Exact Tauri permission allowlist: **29**, with exactly `git_stage` /
  `git_commit` and `allow-git-stage` / `allow-git-commit` added for the `main`
  window.

## Accepted limitations and boundaries

- No guaranteed power-loss durability is claimed; physical power-loss testing
  is not part of this phase.
- Git qualification is limited to the pinned Windows Git executable and tested
  local NTFS behavior. Non-cooperating local writers and other filesystems are
  not universally excluded.
- Static metadata never establishes live CorelDRAW behavior or COM capability.
- No CorelDRAW activation, VBA execution, GMS modification, native code
  execution, or user-repository app-driven Git mutation occurred in this
  continuation.
- Existing large Monaco chunk-size and synthetic MIDL optional-parameter
  warnings remain non-blocking.

## Recommendation

The Phase 3 exit criteria are met within the approved static-analysis and
local-workbench scope. Recommend **GO** for closing Phase 3 and beginning Phase
4 planning after operator acceptance. This is not approval to begin Phase 4
implementation or to widen any native, filesystem, Git, or execution
capability.
