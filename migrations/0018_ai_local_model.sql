-- 0018_ai_local_model - local model settings and sessions (F-04, Gate 6 approved
-- 2027-01-01). History tables are rebuilt because a CHECK cannot be altered.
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
