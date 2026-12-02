# Phase 3 — Exit review

Status: **GO RECOMMENDED** for Phase 3 exit and Phase 4 planning, subject to
operator acceptance. Phase 4 implementation has not started.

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
