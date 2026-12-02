//! Workbench persistence on top of the shared database `Store` (migration
//! 0003 workbench tables + the additive 0004 workspace preferences table).
//!
//! Semantics preserved by this layer:
//! * deleting a recent-history entry never deletes the project row or its
//!   recovery buffers (the FK cascade runs only in the other direction);
//! * recovery quotas are byte limits that refuse, never silently discard:
//!   1 MiB per buffer, 10 MiB per project, 50 buffers per project;
//! * recovery data is never deleted merely because a project is closed —
//!   only an explicit project removal (a destructive operation) cascades.

use macrovix_database::StoreError;
use macrovix_protocol::LayoutState;
use serde_json::Value;
use sqlx::SqlitePool;

/// Hard recovery quotas (bytes / counts). Exceeding one refuses the write;
/// unsaved content is never silently discarded.
pub const MAX_RECOVERY_BUFFER_BYTES: usize = 1024 * 1024;
pub const MAX_RECOVERY_PROJECT_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_RECOVERY_BUFFERS_PER_PROJECT: usize = 50;
/// Recent-project history bound; trimming deletes the oldest history rows only.
pub const MAX_RECENT_PROJECTS: usize = 10;

/// One recovery buffer record; mirrors `editor_recovery_buffers`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RecoveryBufferRecord {
    pub buffer_id: String,
    pub relative_path: String,
    pub is_new_document: bool,
    /// Versioned opaque revision token (`mvxrev-` + 64 lowercase hex); the
    /// zero token (`mvxrev-` + 64 zeros) for new documents never saved.
    pub revision: String,
    /// Full 64-character lowercase SHA-256 hex fingerprint of the on-disk
    /// source at snapshot time (all zeros for new documents not yet on disk).
    pub source_sha256: String,
    pub encoding: String,
    pub has_bom: bool,
    pub line_ending: String,
    pub content: String,
    pub saved_utc: String,
}

/// One registered project row.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProjectRegistration {
    pub project_id: String,
    pub name: String,
    pub manifest_path: String,
    pub created_utc: String,
}

/// One recent-history entry.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RecentProject {
    pub project_id: String,
    pub name: String,
    pub manifest_path: String,
    pub opened_utc: String,
}

pub struct WorkbenchStore {
    pool: SqlitePool,
}

impl WorkbenchStore {
    pub fn new(store: &macrovix_database::Store) -> Self {
        Self {
            pool: store.pool_handle().clone(),
        }
    }

    fn now_utc() -> String {
        rfc3339_utc(std::time::SystemTime::now())
    }

    // ── Project registration ──────────────────────────────────────────────

    pub async fn register_project(
        &self,
        workspace_id: &str,
        project_id: &str,
        name: &str,
        manifest_path: &str,
    ) -> Result<(), StoreError> {
        validate_project_id(project_id)?;
        if name.is_empty() || name.len() > 128 {
            return Err("project name must be 1..=128 characters".into());
        }
        if manifest_path.is_empty() || manifest_path.len() > 1024 {
            return Err("manifest path must be 1..=1024 characters".into());
        }
        sqlx::query(
            "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(project_id)
        .bind(workspace_id)
        .bind(name)
        .bind(manifest_path)
        .bind(Self::now_utc())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn project(
        &self,
        project_id: &str,
    ) -> Result<Option<ProjectRegistration>, StoreError> {
        let row = sqlx::query_as::<_, (String, String, String, String)>(
            "SELECT id, name, manifest_path, created_utc FROM projects WHERE id = ?",
        )
        .bind(project_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(
            |(project_id, name, manifest_path, created_utc)| ProjectRegistration {
                project_id,
                name,
                manifest_path,
                created_utc,
            },
        ))
    }

    /// Resolve only a project registered to the requested workspace. Mutation
    /// authorization uses this rather than trusting a caller-supplied project id.
    pub async fn project_in_workspace(
        &self,
        project_id: &str,
        workspace_id: &str,
    ) -> Result<Option<ProjectRegistration>, StoreError> {
        let row = sqlx::query_as::<_, (String, String, String, String)>(
            "SELECT id, name, manifest_path, created_utc
             FROM projects WHERE id = ? AND workspace_id = ?",
        )
        .bind(project_id)
        .bind(workspace_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(
            |(project_id, name, manifest_path, created_utc)| ProjectRegistration {
                project_id,
                name,
                manifest_path,
                created_utc,
            },
        ))
    }

    /// Explicit project removal — a destructive operation that cascades to
    /// sessions, layout, history and recovery rows. Registering a project and
    /// closing it never reach this path.
    pub async fn remove_project(&self, project_id: &str) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM projects WHERE id = ?")
            .bind(project_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ── Recent-project history ────────────────────────────────────────────

    /// Record an open: upsert the history entry and keep the history bounded by
    /// deleting the oldest rows beyond the limit. Project rows, sessions and
    /// recovery buffers are never touched by the trim.
    pub async fn touch_recent(&self, project_id: &str) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO recent_projects(project_id, opened_utc) VALUES (?, ?)
             ON CONFLICT(project_id) DO UPDATE SET opened_utc = excluded.opened_utc",
        )
        .bind(project_id)
        .bind(Self::now_utc())
        .execute(&self.pool)
        .await?;
        sqlx::query(
            "DELETE FROM recent_projects WHERE id IN (
                 SELECT id FROM recent_projects ORDER BY opened_utc DESC, id DESC LIMIT -1 OFFSET ?
             )",
        )
        .bind(MAX_RECENT_PROJECTS as i64)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Remove a history entry only; the project and its recovery data remain.
    pub async fn remove_recent(&self, project_id: &str) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM recent_projects WHERE project_id = ?")
            .bind(project_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn recent_projects(&self) -> Result<Vec<RecentProject>, StoreError> {
        let rows = sqlx::query_as::<_, (String, String, String, String)>(
            "SELECT p.id, p.name, p.manifest_path, r.opened_utc
             FROM recent_projects r JOIN projects p ON p.id = r.project_id
             ORDER BY r.opened_utc DESC, r.id DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(project_id, name, manifest_path, opened_utc)| RecentProject {
                    project_id,
                    name,
                    manifest_path,
                    opened_utc,
                },
            )
            .collect())
    }

    // ── Editor session & layout snapshots (validated contract JSON) ───────

    pub async fn save_editor_session(
        &self,
        project_id: &str,
        state: &LayoutState,
    ) -> Result<(), StoreError> {
        let json = serde_json::to_string(state)?;
        sqlx::query(
            "INSERT INTO editor_sessions(project_id, session_json, saved_utc) VALUES (?, ?, ?)
             ON CONFLICT(project_id) DO UPDATE SET session_json = excluded.session_json,
             saved_utc = excluded.saved_utc",
        )
        .bind(project_id)
        .bind(json)
        .bind(Self::now_utc())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Reads and re-validates the session against the generated contract; a
    /// stored document that no longer validates is refused, never trusted.
    pub async fn editor_session(
        &self,
        project_id: &str,
    ) -> Result<Option<LayoutState>, StoreError> {
        let json = sqlx::query_scalar::<_, String>(
            "SELECT session_json FROM editor_sessions WHERE project_id = ?",
        )
        .bind(project_id)
        .fetch_optional(&self.pool)
        .await?;
        json.map_or_else(
            || Ok(None),
            |json| {
                serde_json::from_str::<LayoutState>(&json)
                    .map(Some)
                    .map_err(|error| format!("stored session does not validate: {error}").into())
            },
        )
    }

    pub async fn save_layout(
        &self,
        project_id: &str,
        state: &LayoutState,
    ) -> Result<(), StoreError> {
        let json = serde_json::to_string(state)?;
        sqlx::query(
            "INSERT INTO workbench_layout(project_id, layout_json, updated_utc) VALUES (?, ?, ?)
             ON CONFLICT(project_id) DO UPDATE SET layout_json = excluded.layout_json,
             updated_utc = excluded.updated_utc",
        )
        .bind(project_id)
        .bind(json)
        .bind(Self::now_utc())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn layout(&self, project_id: &str) -> Result<Option<LayoutState>, StoreError> {
        let json = sqlx::query_scalar::<_, String>(
            "SELECT layout_json FROM workbench_layout WHERE project_id = ?",
        )
        .bind(project_id)
        .fetch_optional(&self.pool)
        .await?;
        json.map_or_else(
            || Ok(None),
            |json| {
                serde_json::from_str::<LayoutState>(&json)
                    .map(Some)
                    .map_err(|error| format!("stored layout does not validate: {error}").into())
            },
        )
    }

    // ── Recovery buffers (quotas refuse; content is never discarded) ──────

    pub async fn save_recovery_buffer(
        &self,
        project_id: &str,
        record: &RecoveryBufferRecord,
    ) -> Result<(), StoreError> {
        if record.content.len() > MAX_RECOVERY_BUFFER_BYTES {
            return Err(format!(
                "recovery buffer exceeds the {} byte per-buffer limit",
                MAX_RECOVERY_BUFFER_BYTES
            )
            .into());
        }
        let (count, total): (i64, i64) = sqlx::query_as(
            "SELECT COUNT(*), COALESCE(SUM(length(content)), 0)
             FROM editor_recovery_buffers WHERE project_id = ?",
        )
        .bind(project_id)
        .fetch_one(&self.pool)
        .await?;
        let existing_len: Option<i64> = sqlx::query_scalar::<_, i64>(
            "SELECT length(content) FROM editor_recovery_buffers
             WHERE project_id = ? AND buffer_id = ?",
        )
        .bind(project_id)
        .bind(&record.buffer_id)
        .fetch_optional(&self.pool)
        .await?;
        match existing_len {
            Some(old_len) => {
                let projected = total as usize - old_len as usize + record.content.len();
                if projected > MAX_RECOVERY_PROJECT_BYTES {
                    return Err(format!(
                        "recovery buffers would exceed the {MAX_RECOVERY_PROJECT_BYTES} byte per-project limit"
                    )
                    .into());
                }
            }
            None => {
                if count as usize + 1 > MAX_RECOVERY_BUFFERS_PER_PROJECT {
                    return Err(format!(
                        "recovery buffer count would exceed the {MAX_RECOVERY_BUFFERS_PER_PROJECT} buffer limit"
                    )
                    .into());
                }
                if total as usize + record.content.len() > MAX_RECOVERY_PROJECT_BYTES {
                    return Err(format!(
                        "recovery buffers would exceed the {MAX_RECOVERY_PROJECT_BYTES} byte per-project limit"
                    )
                    .into());
                }
            }
        }
        validate_project_id(project_id)?;
        validate_sha256(&record.source_sha256)?;
        if record.buffer_id.is_empty() || record.buffer_id.len() > 64 {
            return Err("recovery buffer id must be 1..=64 characters".into());
        }
        if record.relative_path.is_empty() || record.relative_path.len() > 1024 {
            return Err("recovery relative path must be 1..=1024 characters".into());
        }
        let is_new: i64 = i64::from(record.is_new_document);
        if !crate::is_valid_revision_token(&record.revision) {
            return Err(
                "recovery revision must be a versioned opaque token ('mvxrev-' + 64 lowercase hex)"
                    .into(),
            );
        }
        if record.is_new_document {
            if record.revision != crate::ZERO_REVISION || record.source_sha256 != ZERO_SHA256 {
                return Err(
                    "a new recovery document must carry the zero revision token and a zero fingerprint"
                        .into(),
                );
            }
        } else {
            if record.source_sha256 == ZERO_SHA256 {
                return Err(
                    "an existing recovery document must carry a nonzero fingerprint".into(),
                );
            }
            // Fingerprint consistency: the revision token must be exactly the
            // source fingerprint it claims to describe.
            if record.revision != format!("mvxrev-{}", record.source_sha256) {
                return Err("the recovery revision token must match the source fingerprint".into());
            }
        }
        if !matches!(
            record.encoding.as_str(),
            "utf-8" | "utf-8-bom" | "windows-1252" | "undetermined"
        ) {
            return Err("recovery encoding is not a supported value".into());
        }
        if !matches!(
            record.line_ending.as_str(),
            "lf" | "crlf" | "mixed" | "undetermined"
        ) {
            return Err("recovery line ending is not a supported value".into());
        }
        if (record.encoding == "utf-8-bom") != record.has_bom {
            return Err("recovery BOM flag must match the utf-8-bom encoding".into());
        }
        sqlx::query(
            "INSERT INTO editor_recovery_buffers(
                 project_id, buffer_id, relative_path, is_new_document, revision,
                 source_sha256, encoding, has_bom, line_ending, content, saved_utc)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(project_id, buffer_id) DO UPDATE SET
                 relative_path = excluded.relative_path,
                 is_new_document = excluded.is_new_document,
                 revision = excluded.revision,
                 source_sha256 = excluded.source_sha256,
                 encoding = excluded.encoding,
                 has_bom = excluded.has_bom,
                 line_ending = excluded.line_ending,
                 content = excluded.content,
                 saved_utc = excluded.saved_utc",
        )
        .bind(project_id)
        .bind(&record.buffer_id)
        .bind(&record.relative_path)
        .bind(is_new)
        .bind(&record.revision)
        .bind(&record.source_sha256)
        .bind(&record.encoding)
        .bind(i64::from(record.has_bom))
        .bind(&record.line_ending)
        .bind(&record.content)
        .bind(Self::now_utc())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn recovery_buffers(
        &self,
        project_id: &str,
    ) -> Result<Vec<RecoveryBufferRecord>, StoreError> {
        let rows = sqlx::query_as::<
            _,
            (
                String,
                String,
                i64,
                String,
                String,
                String,
                i64,
                String,
                String,
                String,
            ),
        >(
            "SELECT buffer_id, relative_path, is_new_document, revision, source_sha256,
                    encoding, has_bom, line_ending, content, saved_utc
             FROM editor_recovery_buffers WHERE project_id = ? ORDER BY id",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(
                    buffer_id,
                    relative_path,
                    is_new,
                    revision,
                    source_sha256,
                    encoding,
                    has_bom,
                    line_ending,
                    content,
                    saved_utc,
                )| {
                    RecoveryBufferRecord {
                        buffer_id,
                        relative_path,
                        is_new_document: is_new != 0,
                        revision,
                        source_sha256,
                        encoding,
                        has_bom: has_bom != 0,
                        line_ending,
                        content,
                        saved_utc,
                    }
                },
            )
            .collect())
    }

    pub async fn delete_recovery_buffer(
        &self,
        project_id: &str,
        buffer_id: &str,
    ) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM editor_recovery_buffers WHERE project_id = ? AND buffer_id = ?")
            .bind(project_id)
            .bind(buffer_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ── Workspace-specific preferences ────────────────────────────────────

    pub async fn save_workspace_preferences(
        &self,
        workspace_id: &str,
        preferences: &Value,
    ) -> Result<(), StoreError> {
        if !preferences.is_object() {
            return Err("workspace preferences must be a JSON object".into());
        }
        sqlx::query(
            "INSERT INTO workspace_preferences(workspace_id, json, updated_utc) VALUES (?, ?, ?)
             ON CONFLICT(workspace_id) DO UPDATE SET json = excluded.json,
             updated_utc = excluded.updated_utc",
        )
        .bind(workspace_id)
        .bind(serde_json::to_string(preferences)?)
        .bind(Self::now_utc())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn workspace_preferences(
        &self,
        workspace_id: &str,
    ) -> Result<Option<Value>, StoreError> {
        let json = sqlx::query_scalar::<_, String>(
            "SELECT json FROM workspace_preferences WHERE workspace_id = ?",
        )
        .bind(workspace_id)
        .fetch_optional(&self.pool)
        .await?;
        json.map_or_else(
            || Ok(None),
            |json| {
                serde_json::from_str::<Value>(&json)
                    .map(Some)
                    .map_err(|error| format!("stored preferences do not validate: {error}").into())
            },
        )
    }
}

const ZERO_SHA256: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn validate_project_id(project_id: &str) -> Result<(), StoreError> {
    if project_id.is_empty() || project_id.len() > 64 {
        return Err("project id must be 1..=64 characters".into());
    }
    Ok(())
}

fn validate_sha256(fingerprint: &str) -> Result<(), StoreError> {
    let lowercase_hex = fingerprint.len() == 64
        && fingerprint
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if !lowercase_hex {
        return Err("source fingerprint must be exactly 64 lowercase hex characters".into());
    }
    Ok(())
}

/// RFC 3339 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`) without any new dependency.
pub fn rfc3339_utc(time: std::time::SystemTime) -> String {
    let total_seconds = time
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let days = total_seconds / 86_400;
    let seconds_of_day = total_seconds % 86_400;
    // Howard Hinnant's civil-from-days algorithm.
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    let (hour, minute, second) = (
        seconds_of_day / 3600,
        (seconds_of_day % 3600) / 60,
        seconds_of_day % 60,
    );
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}
