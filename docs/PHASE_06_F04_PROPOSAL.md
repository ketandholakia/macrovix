# F-04 proposal — local model settings (Gates 5 and 6)

Status: **APPROVED 2027-01-01** and built ([ADR-062](adr/ADR-062.md)). Part of the [local model follow-up](PHASE_06_FOLLOWUP_LOCAL_MODEL_PLAN.md).

## Gate 5 — two commands (ACL 56 to 58)

| Command | Takes | Returns | Authorization |
| --- | --- | --- | --- |
| `ai_settings_get` | nothing | `enabled`, `endpoint`, `model` | main window, known workspace |
| `ai_settings_set` | `enabled`, `endpoint` (≤256), `model` (≤128) | the saved values | main window, known workspace |

- Off by default. Only `http://127.0.0.1:port` or `http://[::1]:port` is saved; `localhost`, which settings accept today, will be refused.
- No key field. No workspace trust needed: saving sends nothing, and every request still needs its preview approved. Tools and apply keep their trust and grant checks.
- The settings panel warns that a local server can forward to a cloud service.

Contract changes that go with them: the two types above, `destination` (endpoint and model) on the context preview, and `model` on the final answer. `destination` is empty and the answer stays "Simulated" while AI is off. A server that fails never falls back to the mock.

## Gate 6 — migration `0018_ai_local_model`

Adds the settings table, allows `localEndpoint` sessions and records the model name. SQLite cannot change a `CHECK`, so the three history tables are rebuilt. The children are moved first: dropping `ai_sessions` while they refer to it would delete their rows.

```sql
-- 0018_ai_local_model
CREATE TABLE ai_settings (
    workspace_id TEXT PRIMARY KEY NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    json TEXT NOT NULL CHECK (json_valid(json) AND length(json) <= 4096),
    updated_at INTEGER NOT NULL CHECK (updated_at > 0)
) STRICT;

CREATE TABLE ai_sessions_new (
    session_id TEXT PRIMARY KEY NOT NULL CHECK (length(session_id) BETWEEN 1 AND 64),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    mode TEXT NOT NULL CHECK (mode IN ('ask','plan','edit','agent','debug','review')),
    provider_kind TEXT NOT NULL CHECK (provider_kind IN ('mock','localEndpoint')),
    model TEXT CHECK (model IS NULL OR length(model) BETWEEN 1 AND 128),
    context_digest TEXT NOT NULL CHECK (length(context_digest) = 64),
    consent TEXT CHECK (consent IN ('approved','rejected')),
    started_at INTEGER NOT NULL CHECK (started_at > 0),
    ended_at INTEGER
) STRICT;
INSERT INTO ai_sessions_new
    SELECT session_id, workspace_id, mode, provider_kind, NULL, context_digest, consent,
           started_at, ended_at
    FROM ai_sessions;

CREATE TABLE ai_tool_calls_new (
    record_id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL REFERENCES ai_sessions_new(session_id) ON DELETE CASCADE,
    tool_call_id TEXT NOT NULL CHECK (length(tool_call_id) BETWEEN 1 AND 64),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    status TEXT NOT NULL CHECK (status IN ('pendingApproval','approved','denied','executing','completed','failed','refusedUnsupported')),
    detail TEXT NOT NULL CHECK (length(detail) <= 256),
    recorded_at INTEGER NOT NULL CHECK (recorded_at > 0)
) STRICT;
INSERT INTO ai_tool_calls_new SELECT * FROM ai_tool_calls;

CREATE TABLE ai_diff_proposals_new (
    record_id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL REFERENCES ai_sessions_new(session_id) ON DELETE CASCADE,
    proposal_id TEXT NOT NULL CHECK (length(proposal_id) BETWEEN 1 AND 64),
    target_path TEXT NOT NULL CHECK (length(target_path) BETWEEN 1 AND 260),
    base_revision TEXT NOT NULL CHECK (length(base_revision) = 71),
    digest TEXT NOT NULL CHECK (length(digest) = 64),
    status TEXT NOT NULL CHECK (status IN ('proposed','underReview','approved','rejected','applied','expired','conflict')),
    recorded_at INTEGER NOT NULL CHECK (recorded_at > 0)
) STRICT;
INSERT INTO ai_diff_proposals_new SELECT * FROM ai_diff_proposals;

DROP TABLE ai_tool_calls;
DROP TABLE ai_diff_proposals;
DROP TABLE ai_sessions;
ALTER TABLE ai_sessions_new RENAME TO ai_sessions;
ALTER TABLE ai_tool_calls_new RENAME TO ai_tool_calls;
ALTER TABLE ai_diff_proposals_new RENAME TO ai_diff_proposals;
```

Checked in memory with Node's SQLite, not the version Studio bundles: rows are kept, references follow the renamed table, `cloud` is still refused and deletes still cascade.

**It will change your own Studio database** the first time a build with it runs, including the desktop checks in `verify.ps1`. Older builds may then refuse to open that database. Back it up first if you need to go back.

## Also in F-04, needing no gate

- Cancel must work during a request: run the provider off the async runtime and set the cancel flag without waiting for the session lock.
- Request time limit of 10 minutes.
- Settings controls in the AI panel, with loading, error and unreachable states.
