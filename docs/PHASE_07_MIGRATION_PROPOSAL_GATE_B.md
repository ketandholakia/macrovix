# Gate B proposal — migration 0019 for installed packages

Status: **APPROVED 2027-01-02** (Gate B) as proposed. Built in `T7-04` ([ADR-067](adr/ADR-067.md)). This is for `T7-04` of the [Phase 7 plan](PHASE_07_PLAN.md).

## What the database is for

`T7-04` has to know which versions are installed, which one is active, who signed each, what the operator granted, and what the previous version was. Files stay on disk; the database holds only these facts.

## Proposed SQL (`migrations/0019_packages.sql`)

It only adds three tables. No existing table or row changes.

```sql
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
```

## How `T7-04` would use it

Files, under the application's per-user data folder:

- `packages/<sha256>.mvxpkg`, the signed archive, and `packages/<sha256>/`, its unpacked content. `sha256` is the digest of the archive, and is what the lockfile records. Folder names never come from package text.
- `packages/staging/`, emptied at start.

| Operation | Rule |
| --- | --- |
| Install | Verify, resolve, ask for the requested permissions, unpack to staging, rename into place, then write the rows in one transaction |
| Upgrade | Higher version only. Same kind. A different publisher than the active version is refused unless the operator agrees. New permissions are asked again |
| Activate | One transaction moves the `active` flag, so a crash leaves the old or the new version |
| Rollback | Verify the previous archive again (a revoked publisher or changed file refuses), then move the flag |
| Remove | Refused while another installed package depends on it. Rows go first, then files |
| Recovery | At start, delete staging and any file or folder no row names. A row whose files are missing is reported as broken |

Only the active and the previous version are kept. The lockfile is written from the active rows, not stored. One lock file stops Studio and the command line installing at the same time.

## Decisions to approve

1. **The SQL above**, as `0019`.
2. **Packages are per user, not per workspace.** Templates, snippets and themes are application-wide. Per-workspace installs would need another migration.
3. **No `extensions` table and no stored path.** [DATABASE_SCHEMA.md](DATABASE_SCHEMA.md) and the plan name one. An extension is a package of kind `extension`, so `enabled` sits on `packages` and survives upgrades. Paths are derived from `sha256`, so an edited row cannot point outside the package folder. `DATABASE_SCHEMA.md` would be updated to match.
4. **An audit table** (`package_events`), because [SECURITY_MODEL.md](SECURITY_MODEL.md) asks for approvals and outcomes to be audited. Refusals are not recorded, as a refused package has no proven identity.

## Risks

- **Older builds.** Once `0019` is applied, a Studio build without it refuses to open the database. To go back, restore a backup.
- **Backup.** Studio does not back up before migrating. Copy `studio.sqlite3` before the first run of a build that has `0019`.
- **Not a security boundary.** A program running as you can edit the database. Re-verifying the archive at activation and rollback catches changed packages, not an added trusted key ([ADR-066](adr/ADR-066.md)).
- **Disk.** Two versions of a package can take up to about 1.1 GiB at the format's limits.

## Verification when built

A database at `0018` keeps its rows after `0019`; each constraint refuses bad values; a second active version is refused; install, upgrade, rollback and removal interrupted at each step recover.
