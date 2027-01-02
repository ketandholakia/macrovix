-- 0019_packages - installed packages and their history (T7-04, Gate B).
-- File content and keys that can sign are never stored.
CREATE TABLE packages (
    id TEXT PRIMARY KEY NOT NULL CHECK (length(id) BETWEEN 1 AND 64),
    kind TEXT NOT NULL CHECK (kind IN ('macro','library','template','extension','workflow','theme','metadata')),
    enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0,1)),
    CHECK (enabled = 0 OR kind = 'extension')
) STRICT;

CREATE TABLE package_versions (
    package_id TEXT NOT NULL REFERENCES packages(id) ON DELETE CASCADE,
    version TEXT NOT NULL CHECK (length(version) BETWEEN 5 AND 64),
    sha256 TEXT NOT NULL UNIQUE CHECK (length(sha256) = 64 AND sha256 NOT GLOB '*[^0-9a-f]*'),
    publisher_key TEXT NOT NULL CHECK (length(publisher_key) = 64 AND publisher_key NOT GLOB '*[^0-9a-f]*'),
    manifest TEXT NOT NULL CHECK (json_valid(manifest) AND length(manifest) <= 65536),
    granted_permissions TEXT NOT NULL CHECK (json_valid(granted_permissions) AND length(granted_permissions) <= 128),
    active INTEGER NOT NULL CHECK (active IN (0,1)),
    installed_at INTEGER NOT NULL CHECK (installed_at > 0),
    PRIMARY KEY (package_id, version)
) STRICT;

CREATE UNIQUE INDEX package_versions_one_active
    ON package_versions(package_id) WHERE active = 1;

-- Audit of what the operator did. No foreign key: it outlives removal.
CREATE TABLE package_events (
    event_id INTEGER PRIMARY KEY AUTOINCREMENT,
    package_id TEXT NOT NULL CHECK (length(package_id) BETWEEN 1 AND 64),
    version TEXT NOT NULL CHECK (length(version) BETWEEN 5 AND 64),
    sha256 TEXT NOT NULL CHECK (length(sha256) = 64),
    publisher_key TEXT NOT NULL CHECK (length(publisher_key) = 64),
    action TEXT NOT NULL CHECK (action IN ('installed','upgraded','publisherChanged','rolledBack','removed','enabled','disabled')),
    granted_permissions TEXT NOT NULL CHECK (json_valid(granted_permissions) AND length(granted_permissions) <= 128),
    recorded_at INTEGER NOT NULL CHECK (recorded_at > 0)
) STRICT;
