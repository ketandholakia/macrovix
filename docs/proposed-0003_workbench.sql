-- 0003_workbench — Phase 2 core IDE persistence (PROPOSED, awaiting operator approval)
-- Authoritative project source lives in project directories (macrovix.json manifests);
-- this migration only stores application metadata that references those directories.

CREATE TABLE projects (
    id TEXT PRIMARY KEY NOT NULL CHECK (length(id) > 0),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 128),
    manifest_path TEXT NOT NULL CHECK (length(manifest_path) BETWEEN 1 AND 1024),
    created_utc TEXT NOT NULL CHECK (length(created_utc) BETWEEN 20 AND 64)
) STRICT;

CREATE UNIQUE INDEX projects_unique_manifest_per_workspace
    ON projects(workspace_id, manifest_path);

CREATE TABLE recent_projects (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    opened_utc TEXT NOT NULL CHECK (length(opened_utc) BETWEEN 20 AND 64)
) STRICT;

-- Reopening bumps the existing row's timestamp instead of appending duplicates.
CREATE UNIQUE INDEX recent_projects_unique_project
    ON recent_projects(project_id);

CREATE TABLE editor_sessions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    open_tabs TEXT NOT NULL CHECK (json_valid(open_tabs)),
    active_tab_key TEXT,
    cursor_states TEXT NOT NULL CHECK (json_valid(cursor_states)),
    saved_utc TEXT NOT NULL CHECK (length(saved_utc) BETWEEN 20 AND 64)
) STRICT;

-- One live session row per project; reopening overwrites the previous snapshot.
CREATE UNIQUE INDEX editor_sessions_unique_project
    ON editor_sessions(project_id);

CREATE TABLE editor_recovery_buffers (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    buffer_id TEXT NOT NULL CHECK (length(buffer_id) BETWEEN 1 AND 64),
    relative_path TEXT NOT NULL CHECK (length(relative_path) BETWEEN 1 AND 1024),
    revision INTEGER NOT NULL CHECK (revision >= 0),
    content TEXT NOT NULL,
    saved_utc TEXT NOT NULL CHECK (length(saved_utc) BETWEEN 20 AND 64),
    UNIQUE (project_id, buffer_id)
) STRICT;

CREATE TABLE workbench_layout (
    project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    sidebar_width INTEGER NOT NULL CHECK (sidebar_width BETWEEN 100 AND 4000),
    bottom_panel_height INTEGER NOT NULL CHECK (bottom_panel_height BETWEEN 0 AND 4000),
    updated_utc TEXT NOT NULL CHECK (length(updated_utc) BETWEEN 20 AND 64)
) STRICT;

CREATE INDEX projects_by_workspace ON projects(workspace_id);
CREATE INDEX recent_projects_by_time ON recent_projects(opened_utc DESC);
CREATE INDEX editor_recovery_by_project ON editor_recovery_buffers(project_id);
