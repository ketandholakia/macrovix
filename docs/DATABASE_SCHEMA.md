# MacroVix — Database Schema

Status: proposed baseline v0.1; native capabilities require qualification.

SQLite stores metadata, not authoritative project source. Enable foreign keys per connection, WAL where supported, busy timeout and transactional migrations. Back up before incompatible migration. Secrets stay in OS vault.
| Table | Key and fields |
|---|---|
| workspaces | id, canonical_path unique, trust_state |
| projects | id, workspace_id FK, manifest_path |
| settings | key PK, json_value |
| corel_installations | id, version, edition, architecture, evidence_json |
| corel_capabilities | installation_id FK, capability, status, evidence; composite PK |
| api_members | id, installation_id FK, signature_json, provenance |
| execution_runs | id, project_id FK, session_id, status, started_at, ended_at |
| execution_logs | run_id FK, sequence, level, message; composite PK |
| permission_grants | id, workspace_id FK, scope, subject, expires_at |
| packages | id PK, kind, enabled (extensions only) |
| package_versions | package_id FK, version, sha256, publisher_key, manifest, granted_permissions, active; composite PK |
| package_events | audit of package changes; no FK |
| editor_sessions | id, workspace_id FK, recovery_path |
| audit_events | id, timestamp, action, outcome, correlation_id |
Index foreign keys, run timestamps and API names. Retention configurable; redact sensitive data. Additional tables for layouts, AI history and dependency graph introduced with feature migrations.
