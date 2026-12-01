# T3-09 metadata-read permission proposal

Status: **APPROVED AND ACTIVATED** under the user's T3-09 permission approval
(2026-12-01). The production ACL is exactly 24 individually granted
permissions. No path supplied by the frontend is accepted; no arbitrary file
read is added.

## Exact proposed command

| Field | Proposal |
|---|---|
| Command identifier | `metadata_query` |
| Purpose | Read a bounded search/inspection result from the version-selected local metadata store. Static metadata only; no live object, COM or document inspection. |
| Allowed window | `main` only |
| Request | `{ productVersion: string (1..32), query: string (0..128), view: "types" \| "members" \| "type-detail", typeKind?: ApiTypeKind, memberKind?: MemberInvocation, selectedType?: string (1..255) }`; unknown fields rejected |
| Response | `{ status: "available" \| "missing" \| "invalid" \| "unsupported", match?: "exact" \| "fallback", provenance: string, schemaVersion?: 1 \| 2, contentHash?: string, types: ApiType[] (≤100), members: ApiMemberHit[] (≤100), selectedType?: ApiType, message?: fixed redacted string }` |
| Trust/authorization | Rust-side read-only command gate (`authorize_workbench(studio, false)` or equivalent local read policy), then local application-data metadata root only. Frontend state is not authorization. |
| Filesystem scope | Exactly `<Studio app-local-data>/api-metadata/*.json`; no caller path, import path, project path, environment-variable override from the WebView, recursive enumeration, symlink or reparse traversal. Reject directory/file reparse points. |
| Limits | Dataset file ≤8 MiB; ≤4096 types, ≤512 members/type, bounded parameter/type descriptor depth and strings; ≤100 search results; query ≤128 chars; parse and validation errors become `invalid`, never panic. |
| Negative tests | Exact-allowlist is pinned at 24; unknown request field refused; capability scopes only `main`; unknown/out-of-family version `unsupported`; missing file `missing`; malformed/oversized/schema/hash mismatch fails closed; caller cannot select a path; symlink/reparse directory and file refused by the store; no mutation/native command reachable. |

## Proposed allowlist change

Activated diff: register `metadata_query`, add exactly `allow-metadata-query`
to `capabilities/main.json` (`windows: ["main"]`) and the Rust build manifest,
and pin the 24-entry grant list in tests. No filesystem scope, shell, HTTP, COM,
write authority, migration or dependency was added. CSP and navigation guard
stay unchanged. The command never launches the extractor.
