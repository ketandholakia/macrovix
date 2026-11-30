-- Workspace-specific workbench preferences (additive to 0003_workbench; no
-- existing table or column is modified). One validated JSON preferences
-- document per workspace; the JSON shape is validated by the Rust service
-- before writing and after reading.
CREATE TABLE workspace_preferences (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    json TEXT NOT NULL CHECK (json_valid(json)),
    updated_utc TEXT NOT NULL CHECK (length(updated_utc) BETWEEN 20 AND 64)
) STRICT;
