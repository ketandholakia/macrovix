# T3-10 rename-impact permission proposal

Status: **PROPOSED — NOT APPROVED, NOT REGISTERED, NOT ACTIVATED.** No new
permission has been added. The current 24-command production allowlist remains
unchanged.

## Proposed command

| Field | Proposal |
|---|---|
| Command identifier | `language_rename_impact` |
| Purpose | Return a bounded, report-only list of lexical identifier candidates for one selected declaration in the active workspace index. It does not rename, stage, save, or modify source. |
| Allowed window | `main` only |
| Request | `{ workspaceId: string, relativePath: string, symbolName: string, declarationLine: integer, declarationColumn: integer, indexGeneration: integer }`; unknown fields rejected |
| Response | `{ status: "available" \| "stale" \| "unsupported", indexGeneration: integer, declaration: { relativePath, line, column }, candidateSites: [{ relativePath, line, column }] (≤1000), truncated: boolean, analysisNote: fixed string }` |
| Authorization | Rust-side read-only workspace policy on every call; request generation must match the current immutable index snapshot. |
| Data scope | Existing authorized workspace text/index only. No caller path outside the registered workspace, no new filesystem capability, shell, HTTP, COM, write, or mutation authority. |
| Semantics | Candidate sites come from lexer identifier tokens; comments and strings are excluded. The service does not claim binding resolution and may include shadowed or unresolved same-name identifiers. The UI must label results as candidates and offer no automatic edit. |
| Negative tests | Exact allowlist pinned at 24 until approval; unknown fields and projects refused; stale generation and absent declaration rejected; result cap and truncation pinned; no source mutation or native command reachable. |

## Proposed incremental permission diff

Only after separate approval: register `language_rename_impact`, grant exactly
`allow-language-rename-impact` to `main`, mirror it in the Rust build manifest,
and update the pinned allowlist from 24 to 25. No other permission, filesystem
scope, dependency, migration, CSP, or navigation change is proposed.

The offline service implementation is independent of this proposal and is not
callable from the WebView without the future approved command.
