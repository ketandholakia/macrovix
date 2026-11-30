-- 0003_workbench — Phase 2 core IDE persistence (FINAL, integrity-corrected)
--
-- Authoritative project source lives in project directories (macrovix.json manifests);
-- this migration only stores application metadata that references those directories.
-- Deleting a database row never deletes physical project files.
--
-- STRICT type enforcement: the bundled SQLite 3.54.1 does NOT reject integers into
-- STRICT TEXT columns. The length CHECK, GLOB pattern, FK, unique and enum CHECK
-- constraints below are the authoritative guards; this is expected SQLite behavior
-- (lossless type coercion), not a bundled build defect.

CREATE TABLE projects (
    id TEXT PRIMARY KEY NOT NULL CHECK (length(id) BETWEEN 1 AND 64),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 128),
    manifest_path TEXT NOT NULL CHECK (length(manifest_path) BETWEEN 1 AND 1024),
    created_utc TEXT NOT NULL CHECK (length(created_utc) BETWEEN 20 AND 64)
) STRICT;

-- One manifest registration per workspace; the canonical filesystem identity is
-- resolved by the workbench service (handle-based), not by string comparison.
CREATE UNIQUE INDEX projects_unique_manifest_per_workspace
    ON projects(workspace_id, manifest_path);

-- Bounded recent-project history. One row per project (UNIQUE FK) and removing an
-- entry never deletes the project row or its recovery data; the application keeps
-- the history bounded by deleting the oldest rows beyond the limit.
CREATE TABLE recent_projects (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT NOT NULL UNIQUE REFERENCES projects(id) ON DELETE CASCADE,
    opened_utc TEXT NOT NULL CHECK (length(opened_utc) BETWEEN 20 AND 64)
) STRICT;

CREATE INDEX recent_projects_by_time ON recent_projects(opened_utc DESC);

-- One persisted session snapshot per project. The JSON shape is validated against
-- the generated workbench contracts by the Rust service before writing and after
-- reading; SQLite enforces well-formed JSON only.
CREATE TABLE editor_sessions (
    project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    session_json TEXT NOT NULL CHECK (json_valid(session_json)),
    saved_utc TEXT NOT NULL CHECK (length(saved_utc) BETWEEN 20 AND 64)
) STRICT;

-- Editor groups, split state, panel visibility and dimensions as one validated JSON
-- document (LayoutState contract); no duplicate columns for values the JSON carries.
CREATE TABLE workbench_layout (
    project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    layout_json TEXT NOT NULL CHECK (json_valid(layout_json)),
    updated_utc TEXT NOT NULL CHECK (length(updated_utc) BETWEEN 20 AND 64)
) STRICT;

-- Unsaved-content recovery buffers with durable source identity and integrity
-- metadata. One buffer per open modified document per project.
CREATE TABLE editor_recovery_buffers (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    buffer_id TEXT NOT NULL CHECK (length(buffer_id) BETWEEN 1 AND 64),
    relative_path TEXT NOT NULL CHECK (length(relative_path) BETWEEN 1 AND 1024),
    -- 0 = the document exists on disk (revision refers to the saved revision);
    -- 1 = a new document that has never been saved (revision is 0).
    is_new_document INTEGER NOT NULL CHECK (is_new_document IN (0,1)),
    revision INTEGER NOT NULL CHECK (revision >= 0),
    -- SHA-256 fingerprint of the on-disk source at recovery-snapshot time; exactly
    -- 64 lowercase hex characters. All zeros for new documents not yet on disk.
    source_sha256 TEXT NOT NULL CHECK (
        length(source_sha256) = 64
        AND source_sha256 GLOB '[0-9a-f]*[0-9a-f]'
        AND source_sha256 NOT GLOB '*[^0-9a-f]*'
    ),
    encoding TEXT NOT NULL CHECK (encoding IN ('utf-8','utf-8-bom','windows-1252','undetermined')),
    has_bom INTEGER NOT NULL CHECK (has_bom IN (0,1)),
    line_ending TEXT NOT NULL CHECK (line_ending IN ('lf','crlf','mixed','undetermined')),
    -- The unsaved content as text; bounded by the application to 1 MiB per buffer.
    content TEXT NOT NULL,
    saved_utc TEXT NOT NULL CHECK (length(saved_utc) BETWEEN 20 AND 64),
    UNIQUE (project_id, buffer_id),
    -- Integrity consistency: new documents must carry a zero fingerprint and zero
    -- revision; existing documents must carry a nonzero fingerprint.
    CHECK (
        (is_new_document = 1 AND revision = 0 AND source_sha256 = '0000000000000000000000000000000000000000000000000000000000000000')
        OR
        (is_new_document = 0 AND source_sha256 != '0000000000000000000000000000000000000000000000000000000000000000')
    ),
    -- BOM consistency: has_bom is only meaningful for utf-8-bom; all other encodings
    -- must have has_bom = 0.
    CHECK (
        (encoding = 'utf-8-bom' AND has_bom = 1)
        OR (encoding != 'utf-8-bom' AND has_bom = 0)
    )
) STRICT;

CREATE INDEX editor_recovery_by_project ON editor_recovery_buffers(project_id);
