# Phase 6 — T6-08 permission, command and migration proposal

Status: **APPROVED 2026-12-31** (all four recommendations) and implemented ([ADR-059](adr/ADR-059.md)). The desktop step of §7 is `apps/studio/e2e/stage-ai-acceptance.mjs` since `T6-09` (debug build with a disposable state directory), not `desktop-ui.mjs`. This is Gate 2 of [PHASE_06_PLAN.md](PHASE_06_PLAN.md).

## 1. Decisions needed

| # | Question | Recommendation |
| --- | --- | --- |
| D1 | Add six AI commands (ACL `50 -> 56`)? | Yes |
| D2 | Add migration `0017_ai_history.sql` (three tables)? | Yes |
| D3 | With no real provider yet, what answers? | The offline mock, labelled **Simulated** on every answer |
| D4 | No production code marks a workspace trusted. Change that here? | No |

**D3.** A real provider needs an HTTP client (Gate 3) and egress activation (Gate 4). Alternatives: register the mock in debug builds only, or delay `T6-08` until a provider exists. The mock returns fixed text and sends nothing.

**D4.** `set_trust` and `issue_grant` are called only from tests. The `T6-05` and `T6-06` rules need a trusted workspace for every tool and every apply, so in the shipped app those would be refused. Context preview, consent and a simulated answer would work. Proposal and tool paths would be proven by Rust tests that set trust. A way for the operator to trust a workspace adds authority for execution and build features too, so it should be its own proposal.

## 2. Capability diff

`apps/studio/src-tauri/capabilities/main.json` (`main` window only), and the same six names in the `build.rs` command list:

```diff
     "allow-debug-external-resolve-recovery",
-    "allow-batch-external-run"
+    "allow-batch-external-run",
+    "allow-ai-context-preview",
+    "allow-ai-context-decide",
+    "allow-ai-tool-decide",
+    "allow-ai-proposal-decide",
+    "allow-ai-proposal-apply",
+    "allow-ai-cancel"
```

There is deliberately no command to invoke a tool or to create a proposal: only the provider loop inside Rust can ask for those. There is no command to store a provider key.

## 3. Commands

Every command refuses a window other than `main`, resolves `projectId` as the Git commands do (registered project under the app's `projects` directory), and returns fixed error strings. Listing a command in the capability grants no authority by itself.

| Command | Input | Result | Writes | Refuses |
| --- | --- | --- | --- | --- |
| `ai_context_preview` | project, mode, prompt (at most 16384 bytes), up to 16 relative paths, include-diff flag | preview and digest | session row | bad paths, `.git`, credential-named files, a second active session |
| `ai_context_decide` | session, digest, decision | next step | session state | digest mismatch, repeat decision |
| `ai_tool_decide` | session, call id, decision | next step | tool-call rows | unknown or stale call, untrusted workspace, macro, terminal |
| `ai_proposal_decide` | session, proposal id, digest, decision | nothing | proposal state | digest mismatch, expired |
| `ai_proposal_apply` | session, proposal id | next step | **the target file**, proposal state | not approved, untrusted, expired, file changed |
| `ai_cancel` | session | nothing | session state | unknown session |

`ai_proposal_apply` is the only command that can change a workspace file. It uses `ProjectService::save_document` at the reviewed revision.

## 4. Migration `0017_ai_history.sql`

No prompt, context, file content, tool argument, tool result or key is stored.

```sql
CREATE TABLE ai_sessions (
    session_id TEXT PRIMARY KEY NOT NULL CHECK (length(session_id) BETWEEN 1 AND 64),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    mode TEXT NOT NULL CHECK (mode IN ('ask','plan','edit','agent','debug','review')),
    provider_kind TEXT NOT NULL CHECK (provider_kind IN ('mock')),
    context_digest TEXT NOT NULL CHECK (length(context_digest) = 64),
    consent TEXT CHECK (consent IN ('approved','rejected')),
    started_at INTEGER NOT NULL CHECK (started_at > 0),
    ended_at INTEGER
) STRICT;

CREATE TABLE ai_tool_calls (
    record_id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL REFERENCES ai_sessions(session_id) ON DELETE CASCADE,
    tool_call_id TEXT NOT NULL CHECK (length(tool_call_id) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    status TEXT NOT NULL CHECK (status IN ('pendingApproval','approved','denied','executing','completed','failed','refusedUnsupported')),
    detail TEXT NOT NULL CHECK (length(detail) <= 256),
    recorded_at INTEGER NOT NULL CHECK (recorded_at > 0)
) STRICT;

CREATE TABLE ai_diff_proposals (
    record_id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL REFERENCES ai_sessions(session_id) ON DELETE CASCADE,
    proposal_id TEXT NOT NULL CHECK (length(proposal_id) BETWEEN 1 AND 64),
    target_path TEXT NOT NULL CHECK (length(target_path) BETWEEN 1 AND 260),
    base_revision TEXT NOT NULL CHECK (length(base_revision) = 71),
    digest TEXT NOT NULL CHECK (length(digest) = 64),
    status TEXT NOT NULL CHECK (status IN ('proposed','underReview','approved','rejected','applied','expired','conflict')),
    recorded_at INTEGER NOT NULL CHECK (recorded_at > 0)
) STRICT;
```

`ai_tool_calls` and `ai_diff_proposals` are append-only: one row per state change. Only new tables are added. Pending proposals are not restored after a restart.

## 5. Also included in `T6-08`

- Contract additions for the request and step types in `contracts/ai.schema.json`, with regenerated bindings.
- A production tool host for `readSearch`, `apiLookup`, `inspectSelection` and `proposePatch`, each parsing its own arguments. `validateBuild` stays refused until it is wired to the existing build gate in a later proposal.
- A Tauri `AiClient` in Studio, and controls to choose what context to include (the open file, the Git diff).
- Every adapter wrapped in `RedactingAdapter`.

## 6. Not included

No network access, new dependency, provider settings or key entry, trust or grant change, native CorelDRAW reach, macro execution or shell.

## 7. Required tests

- Each command refuses a non-`main` window, an unknown project and a path outside the project.
- Restricted workspace: tools and apply are refused and the file is unchanged.
- Replayed, stale and mismatched decisions are refused.
- After a full run, no database row contains the prompt, file content or a stored key.
- Migration applies to a database at `0016` and keeps its rows.
- The capability file and `build.rs` list exactly 56 commands.
- `scripts/verify.ps1` passes, with a desktop smoke step that previews context and rejects it.

## 8. Rollback

Remove the six capability entries and commands; the panel returns to "not available". The `0017` tables are only used by these commands and can stay.
