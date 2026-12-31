-- 0017_ai_history - AI session, tool-call and proposal history (T6-08, approved
-- 2026-12-31). No prompt, context, file content, tool argument, result or key is stored.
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
