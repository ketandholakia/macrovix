CREATE TABLE authorization_grants (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    scope TEXT NOT NULL CHECK (scope IN ('connect_read_only')),
    expires_at INTEGER NOT NULL CHECK (expires_at > 0),
    revoked_at INTEGER CHECK (revoked_at IS NULL OR revoked_at > 0)
) STRICT;

CREATE INDEX authorization_grants_lookup
    ON authorization_grants(actor, workspace_id, scope);
