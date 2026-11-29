CREATE TABLE application_settings (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    json TEXT NOT NULL CHECK (json_valid(json))
) STRICT;

CREATE TABLE workspaces (
    id TEXT PRIMARY KEY NOT NULL CHECK (length(id) > 0),
    canonical_path TEXT NOT NULL UNIQUE CHECK (length(canonical_path) > 0)
) STRICT;

CREATE TABLE workspace_trust (
    workspace_id TEXT PRIMARY KEY NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    trusted INTEGER NOT NULL CHECK (trusted IN (0, 1))
) STRICT;

CREATE TABLE installations (
    id TEXT PRIMARY KEY NOT NULL,
    executable TEXT NOT NULL,
    build TEXT NOT NULL,
    architecture TEXT NOT NULL
) STRICT;

CREATE TABLE capability_evidence (
    installation_id TEXT NOT NULL REFERENCES installations(id) ON DELETE CASCADE,
    operation TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('verified','extracted','unsupported','unknown')),
    provenance TEXT NOT NULL,
    PRIMARY KEY (installation_id, operation)
) STRICT;

CREATE TABLE diagnostic_events (
    correlation_id TEXT PRIMARY KEY NOT NULL,
    category TEXT NOT NULL,
    occurred_at TEXT NOT NULL,
    outcome TEXT NOT NULL CHECK (outcome IN ('NOT_DISPATCHED','SUCCEEDED','FAILED','UNKNOWN'))
) STRICT;

CREATE TABLE recovery_state (
    installation_id TEXT PRIMARY KEY NOT NULL REFERENCES installations(id) ON DELETE CASCADE,
    process_id INTEGER NOT NULL CHECK (process_id > 0),
    process_started_at TEXT NOT NULL,
    outcome TEXT NOT NULL CHECK (outcome IN ('NOT_DISPATCHED','SUCCEEDED','FAILED','UNKNOWN')),
    reconciled INTEGER NOT NULL CHECK (reconciled IN (0,1))
) STRICT;
