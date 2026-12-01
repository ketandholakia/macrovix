# Phase 3 — Language command permission proposal (T3-07 gate)

Status: **APPROVED AND ACTIVATED (2026-12-01).** The exact diff below was
reviewed and approved, applied in the same reviewed form as the Phase 2 command
activation, and verified end to end (see
[PHASE_03_EVIDENCE.md](PHASE_03_EVIDENCE.md)). The allowlist is now 23 commands;
all five language commands remain read-only with zero filesystem scope and no
native/COM authority.

## Context

Phase 2's exact allowlist is 18 commands (15 workbench + 3 mock) registered in
`apps/studio/src-tauri/src/main.rs` and granted per-command by the
capability ACL with negative tests enforcing the exact set
(`security_tests::capability_grants_exactly_the_approved_allowlist`,
`registered_commands_match_the_capability_grants`). The proposal below adds
language-only commands; the count in the exact-allowlist test is updated as
part of the same reviewed diff.

All commands are **read-only over local text already decoded by the
authorized Phase 2 workspace services**. None of them adds write authority,
filesystem scope, or native/COM capability. Analysis is pure computation
(bounded lexer/parser/resolution/index); no VBA is ever executed.

## Command-by-command proposal

### `language_analyze`

| Field | Value |
|---|---|
| Purpose | Diagnostics + module symbols for one open buffer (version-tagged). |
| Request | `AnalyzeRequest` (`contracts/language.schema.json`): requestId, documentKey, bufferVersion, text ≤ 2 MiB. |
| Response | `AnalyzeResult`: diagnostics ≤ 200 (+ truncation marker), symbols ≤ 400, truncated flag, tagged with requestId/documentKey/bufferVersion. |
| Allowed window | `main` only. |
| Workspace trust | Requires an open, registered workspace (project must be open in the workbench session); works in restricted (read-only) workspaces — no write authority created. |
| Filesystem scope | None. The command never touches the filesystem; the frontend sends already-decoded buffer text. |
| Resource limits | 2 MiB text cap refused before parsing; ≤ 200 diagnostics; bounded parse (recursion ≤ 64, guaranteed termination). |
| Cancellation | Stateless single-parse per call (measured < 1 ms typical); the frontend drops stale results by bufferVersion instead of cancelling in-flight work. |
| Negative security tests | Unregistered command invocation rejected by ACL; oversized text refused with a single diagnostic; no path argument exists to traverse; results for superseded bufferVersions are dropped by the frontend (tested at T3-07). |

### `language_completion`

| Field | Value |
|---|---|
| Purpose | Scope-aware completion list at a caret position. |
| Request | `CompletionRequest` (line/column UTF-16, text, bufferVersion). |
| Response | `CompletionResult`: ≤ 100 items, provenance `static-analysis`/`unresolved`, truncated flag. |
| Allowed window / trust / fs scope | Same as `language_analyze`. |
| Resource limits | ≤ 100 items; document-local parse plus bounded index augmentation (≤ 200 indexed candidates scanned). |
| Cancellation | Same stateless model. |
| Negative security tests | As above; index augmentation never exposes another workspace's symbols (workspace-keyed index; tested). |

### `language_hover`

| Field | Value |
|---|---|
| Purpose | Hover text for the identifier at a caret (scope-aware, cross-module, ambiguity explicit). |
| Request / Response | `HoverRequest` / `HoverResult` (contents ≤ 2048 code points, provenance). |
| Allowed window / trust / fs scope | Same as `language_analyze`. |
| Resource limits | Single parse + bounded index lookup (all-candidate lists bounded by file count). |
| Cancellation | Stateless. |
| Negative security tests | As above. |

### `language_signature`

| Field | Value |
|---|---|
| Purpose | Signature help for the call containing the caret (token-aware). |
| Request / Response | `SignatureHelpRequest` / `SignatureHelpResult` (signatures ≤ declared candidates, activeSignature/activeParameter ≤ 255, ambiguous flag, provenance). |
| Allowed window / trust / fs scope | Same as `language_analyze`. |
| Resource limits | Bounded token scan + bounded resolution. |
| Cancellation | Stateless. |
| Negative security tests | As above. |

### `language_workspace_symbols`

| Field | Value |
|---|---|
| Purpose | Bounded workspace symbol query (palette/object-browser backing). |
| Request | New contract def proposed for T3-07: `WorkspaceSymbolsRequest { requestId, documentKey?, bufferVersion, query ≤ 64 chars }` — query is a folded-name prefix. |
| Response | New def: `WorkspaceSymbolsResult { requestId, bufferVersion, symbols ≤ 200 (contract `Symbol` + module identity), truncated }`. |
| Allowed window / trust / fs scope | Same as `language_analyze`; reads only from the in-memory index of the open workspace. |
| Resource limits | ≤ 200 results; index itself bounded (512 files / 256 KiB / 32 MiB). |
| Cancellation | Queries are bounded scans of the snapshot; sweep refresh is triggered by explicit workbench events, never per keystroke. |
| Negative security tests | Workspace-key isolation: a query against workspace A cannot return workspace B's symbols (tested at the index layer; command-level test repeats it). |

## Explicitly NOT proposed

- `language_definition` / `language_references` / `language_rename_check` /
  `api_browser_query` / `git_*` — later slices (T3-08..T3-12) with their own
  review gates; definition/references can be served through
  `language_workspace_symbols` + hover initially if the operator prefers the
  smallest diff.
- Any mutation command: the language service has no write path at all.
- Any CorelDRAW/native/COM capability: unchanged from Phase 2.

## Activation mechanics (post-approval, T3-07 implementation)

1. Handlers added in `apps/studio/src-tauri/src/workbench_commands.rs` (or a
   sibling `language_commands.rs`) delegating to the `macrovix-workbench`
   language façade and index.
2. `generate_handler![…]` extended with the five commands; capability ACL
   extended with per-command grants (read-only class, workspace-trust
   precondition).
3. `capability_grants_exactly_the_approved_allowlist` updated to the new
   exact set; ACL rejection tested for every unregistered name (the negative
   test infrastructure from Phase 2 is reused).
4. CSP and navigation guard unchanged.
5. Real-window acceptance (diagnostics appear/clear while typing, completion
   offline) added to `desktop-workbench.mjs` in T3-07 per the plan.

## Activation record (2026-12-01)

Applied as reviewed, with one clarification recorded at activation time:

- The five commands are registered in
  `apps/studio/src-tauri/src/language_commands.rs`, granted individually in
  `capabilities/main.json` (exact 23-entry set, main window only) and pinned by
  `security_tests::language_commands_are_read_only_and_exactly_granted`.
- `language_analyze`/`language_completion`/`language_hover`/`language_signature`
  still receive already-decoded buffer text and request no path. Completion,
  hover and signature may additionally consult the project-keyed workspace
  index for cross-module symbols.
- **Clarification:** that index is built by the command layer through the
  already-authorized Phase 2 workspace **read** services (containment, reparse
  policy, encoding decode); the index crate itself performs no filesystem
  access. No new capability, scope or permission was needed for this, and no
  write authority is created. The index sweep is bounded (512 files / 256 KiB
  per file / 32 MiB) and project-scoped.
