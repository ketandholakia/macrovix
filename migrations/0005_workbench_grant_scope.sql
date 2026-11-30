-- Rebuild of authorization_grants to widen the scope CHECK with the operator-
-- controlled local workbench mutation scope. Additive to the recorded history:
-- all existing rows are copied verbatim and the original table is replaced;
-- no column, semantics or existing scope value is changed. The new scope is
-- refused for legacy writers because it is issued only by operator action.
CREATE TABLE authorization_grants_wide (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    scope TEXT NOT NULL CHECK (scope IN ('connect_read_only', 'workbench_write')),
    expires_at INTEGER NOT NULL CHECK (expires_at > 0),
    revoked_at INTEGER CHECK (revoked_at IS NULL OR revoked_at > 0)
) STRICT;

INSERT INTO authorization_grants_wide(id, actor, workspace_id, scope, expires_at, revoked_at)
    SELECT id, actor, workspace_id, scope, expires_at, revoked_at FROM authorization_grants;

DROP TABLE authorization_grants;

ALTER TABLE authorization_grants_wide RENAME TO authorization_grants;

CREATE INDEX authorization_grants_lookup
    ON authorization_grants(actor, workspace_id, scope);
