-- Rebuild of editor_recovery_buffers to carry the versioned opaque revision
-- token (TEXT) instead of the legacy numeric revision. The conversion is
-- deterministic and lossless: every existing row's new revision token is
-- derived from its stored source fingerprint (the authoritative identity),
-- never from the superseded numeric value. All other columns, indexes and
-- constraints are preserved; no previously applied migration is rewritten.
--
-- Token format: 'mvxrev-' + exactly 64 lowercase hex characters. New documents
-- (is_new_document = 1) carry the all-zero fingerprint and the zero token;
-- existing documents carry 'mvxrev-' + source_sha256.
CREATE TABLE editor_recovery_buffers_v2 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    buffer_id TEXT NOT NULL CHECK (length(buffer_id) BETWEEN 1 AND 64),
    relative_path TEXT NOT NULL CHECK (length(relative_path) BETWEEN 1 AND 1024),
    is_new_document INTEGER NOT NULL CHECK (is_new_document IN (0,1)),
    -- Versioned opaque revision token: 'mvxrev-' + exactly 64 lowercase hex.
    revision TEXT NOT NULL CHECK (
        length(revision) = 71
        AND revision GLOB 'mvxrev-*'
        AND substr(revision, 8) NOT GLOB '*[^0-9a-f]*'
        AND substr(revision, 8) GLOB '[0-9a-f]*[0-9a-f]'
    ),
    -- SHA-256 fingerprint of the on-disk source at recovery-snapshot time;
    -- exactly 64 lowercase hex characters. All zeros for new documents not yet
    -- on disk.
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
    -- Integrity consistency: the revision token is exactly the versioned source
    -- fingerprint; new documents carry the zero fingerprint and zero token.
    CHECK (
        (is_new_document = 1
            AND source_sha256 = '0000000000000000000000000000000000000000000000000000000000000000'
            AND revision = 'mvxrev-0000000000000000000000000000000000000000000000000000000000000000')
        OR
        (is_new_document = 0
            AND source_sha256 != '0000000000000000000000000000000000000000000000000000000000000000'
            AND revision = 'mvxrev-' || source_sha256)
    ),
    -- BOM consistency: has_bom is only meaningful for utf-8-bom; all other encodings
    -- must have has_bom = 0.
    CHECK (
        (encoding = 'utf-8-bom' AND has_bom = 1)
        OR (encoding != 'utf-8-bom' AND has_bom = 0)
    )
) STRICT;

INSERT INTO editor_recovery_buffers_v2(
        id, project_id, buffer_id, relative_path, is_new_document, revision,
        source_sha256, encoding, has_bom, line_ending, content, saved_utc)
    SELECT id, project_id, buffer_id, relative_path, is_new_document,
        CASE WHEN is_new_document = 1
            THEN 'mvxrev-0000000000000000000000000000000000000000000000000000000000000000'
            ELSE 'mvxrev-' || source_sha256
        END,
        source_sha256, encoding, has_bom, line_ending, content, saved_utc
    FROM editor_recovery_buffers;

DROP TABLE editor_recovery_buffers;

ALTER TABLE editor_recovery_buffers_v2 RENAME TO editor_recovery_buffers;

CREATE INDEX editor_recovery_by_project ON editor_recovery_buffers(project_id);
