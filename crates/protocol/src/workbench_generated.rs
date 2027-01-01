// Generated from contracts/workbench.schema.json; run pnpm generate:workbench.

use serde::{Deserialize, Serialize};

pub const WORKBENCH_PROTOCOL_MAJOR: u16 = 1;
pub const WORKBENCH_PROTOCOL_MINOR: u16 = 0;

pub type RelativePath = String;

pub type DocumentKey = String;

pub type ProjectId = String;

pub type ProjectName = String;

pub type SchemaVersion = u32;

pub type Revision = String;

pub type UtcTimestamp = String;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EncodingKind {
    #[serde(rename = "utf-8")]
    Utf8,
    #[serde(rename = "utf-8-bom")]
    Utf8Bom,
    #[serde(rename = "windows-1252")]
    Windows1252,
    #[serde(rename = "undetermined")]
    Undetermined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineEndingKind {
    #[serde(rename = "lf")]
    Lf,
    #[serde(rename = "crlf")]
    Crlf,
    #[serde(rename = "mixed")]
    Mixed,
    #[serde(rename = "undetermined")]
    Undetermined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConflictKind {
    #[serde(rename = "external-modification")]
    ExternalModification,
    #[serde(rename = "missing-on-disk")]
    MissingOnDisk,
    #[serde(rename = "locked")]
    Locked,
    #[serde(rename = "none")]
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectTemplate {
    #[serde(rename = "vba-module")]
    VbaModule,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectIdentity {
    pub project_id: String,
    pub name: String,
    pub schema_version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DocumentIdentity {
    pub relative_path: String,
    pub document_key: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileMetadata {
    pub relative_path: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_utc: Option<String>,
    pub is_directory: bool,
    pub is_read_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EncodingMetadata {
    pub encoding: String,
    pub line_ending: String,
    pub has_bom: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConflictResult {
    pub relative_path: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_disk_revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecoveryMetadata {
    pub buffer_id: String,
    pub relative_path: String,
    pub revision: String,
    pub saved_utc: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditorPosition {
    pub document_key: String,
    pub line: u32,
    pub column: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection_line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection_column: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditorGroup {
    pub tabs: Vec<DocumentIdentity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_tab_key: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditorViewState {
    pub document_key: String,
    pub group_id: String,
    pub state: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchRequest {
    pub pattern: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
    pub max_results: u32,
    pub max_file_bytes: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchMatch {
    pub relative_path: String,
    pub line: u32,
    pub column: u32,
    pub length: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchResult {
    pub matches: Vec<SearchMatch>,
    pub truncated: bool,
    pub files_searched: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LayoutState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom_panel_height: Option<u32>,
    pub open_tabs: Vec<DocumentIdentity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_tab_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_positions: Option<Vec<EditorPosition>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_groups: Option<Vec<EditorGroup>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_view_states: Option<Vec<EditorViewState>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateProjectRequest {
    pub name: String,
    pub template: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_dir: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateProjectResult {
    pub project: ProjectIdentity,
    pub manifest_path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenProjectRequest {
    pub manifest_path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceAccess {
    pub trusted: bool,
    pub write_expires_at: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AccessGrantRequest {
    pub hours: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenProjectResult {
    pub project: ProjectIdentity,
    pub source_dir: String,
}

pub const WORKBENCH_TYPES: &[&str] = &[
    "RelativePath",
    "DocumentKey",
    "ProjectId",
    "ProjectName",
    "SchemaVersion",
    "Revision",
    "UtcTimestamp",
    "EncodingKind",
    "LineEndingKind",
    "ConflictKind",
    "ProjectTemplate",
    "ProjectIdentity",
    "DocumentIdentity",
    "FileMetadata",
    "EncodingMetadata",
    "ConflictResult",
    "RecoveryMetadata",
    "EditorPosition",
    "EditorGroup",
    "EditorViewState",
    "SearchRequest",
    "SearchMatch",
    "SearchResult",
    "LayoutState",
    "CreateProjectRequest",
    "CreateProjectResult",
    "OpenProjectRequest",
    "OpenProjectResult",
    "WorkspaceAccess",
    "AccessGrantRequest",
];

pub fn is_known_workbench_type(type_: &str) -> bool {
    WORKBENCH_TYPES.contains(&type_)
}

pub fn check_workbench_value(type_: &str, value: &serde_json::Value) -> Result<(), &'static str> {
    match type_ {
        "RelativePath" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 260, "", ""))
            .map(drop),
        "DocumentKey" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 260, "", ""))
            .map(drop),
        "ProjectId" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 64, "", ""))
            .map(drop),
        "ProjectName" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 128, "", ""))
            .map(drop),
        "SchemaVersion" => parse::<u32>(value)
            .and_then(|parsed| bounded_u32(parsed, 1, 65535))
            .map(drop),
        "Revision" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 71, 71, "mvxrev-", "0123456789abcdef"))
            .map(drop),
        "UtcTimestamp" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 20, 64, "", ""))
            .map(drop),
        "EncodingKind" => parse::<EncodingKind>(value).map(drop),
        "LineEndingKind" => parse::<LineEndingKind>(value).map(drop),
        "ConflictKind" => parse::<ConflictKind>(value).map(drop),
        "ProjectTemplate" => parse::<ProjectTemplate>(value).map(drop),
        "ProjectIdentity" => {
            let parsed = object::<ProjectIdentity>(value)?;
            bounds_project_identity(&parsed)
        }
        "DocumentIdentity" => {
            let parsed = object::<DocumentIdentity>(value)?;
            bounds_document_identity(&parsed)
        }
        "FileMetadata" => {
            let parsed = object::<FileMetadata>(value)?;
            bounds_file_metadata(&parsed)
        }
        "EncodingMetadata" => object::<EncodingMetadata>(value).map(drop),
        "ConflictResult" => {
            let parsed = object::<ConflictResult>(value)?;
            bounds_conflict_result(&parsed)
        }
        "RecoveryMetadata" => {
            let parsed = object::<RecoveryMetadata>(value)?;
            bounds_recovery_metadata(&parsed)
        }
        "EditorPosition" => {
            let parsed = object::<EditorPosition>(value)?;
            bounds_editor_position(&parsed)
        }
        "EditorGroup" => {
            let parsed = object::<EditorGroup>(value)?;
            bounds_editor_group(&parsed)
        }
        "EditorViewState" => {
            let parsed = object::<EditorViewState>(value)?;
            bounds_editor_view_state(&parsed)
        }
        "SearchRequest" => {
            let parsed = object::<SearchRequest>(value)?;
            bounds_search_request(&parsed)
        }
        "SearchMatch" => {
            let parsed = object::<SearchMatch>(value)?;
            bounds_search_match(&parsed)
        }
        "SearchResult" => {
            let parsed = object::<SearchResult>(value)?;
            bounds_search_result(&parsed)
        }
        "LayoutState" => {
            let parsed = object::<LayoutState>(value)?;
            bounds_layout_state(&parsed)
        }
        "CreateProjectRequest" => {
            let parsed = object::<CreateProjectRequest>(value)?;
            bounds_create_project_request(&parsed)
        }
        "CreateProjectResult" => {
            let parsed = object::<CreateProjectResult>(value)?;
            bounds_create_project_result(&parsed)
        }
        "OpenProjectRequest" => {
            let parsed = object::<OpenProjectRequest>(value)?;
            bounds_open_project_request(&parsed)
        }
        "OpenProjectResult" => {
            let parsed = object::<OpenProjectResult>(value)?;
            bounds_open_project_result(&parsed)
        }
        "WorkspaceAccess" => object::<WorkspaceAccess>(value).map(drop),
        "AccessGrantRequest" => {
            let parsed = object::<AccessGrantRequest>(value)?;
            bounds_access_grant_request(&parsed)
        }
        _ => Err("unknown workbench type"),
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Result<T, &'static str> {
    serde_json::from_value(value.clone()).map_err(|_| "contract violation")
}

fn object<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Result<T, &'static str> {
    if !value.is_object() {
        return Err("contract violation");
    }
    parse(value)
}

fn bounded(value: &str, minimum: usize, maximum: usize) -> Result<(), &'static str> {
    // JSON Schema string lengths count code points, not UTF-16 units.
    let length = value.chars().count();
    if length < minimum || length > maximum {
        return Err("contract violation");
    }
    Ok(())
}

fn shaped(
    value: &str,
    minimum: usize,
    maximum: usize,
    prefix: &str,
    tail_charset: &str,
) -> Result<(), &'static str> {
    bounded(value, minimum, maximum)?;
    if !value.starts_with(prefix) {
        return Err("contract violation");
    }
    // An empty charset means "no constraint" (only used by unshaped strings).
    if !tail_charset.is_empty()
        && !value[prefix.len()..]
            .chars()
            .all(|character| tail_charset.contains(character))
    {
        return Err("contract violation");
    }
    Ok(())
}

fn bounded_u64(value: u64, minimum: u64, maximum: u64) -> Result<(), &'static str> {
    if value < minimum || value > maximum {
        return Err("contract violation");
    }
    Ok(())
}

fn bounded_u32(value: u32, minimum: u32, maximum: u32) -> Result<(), &'static str> {
    if value < minimum || value > maximum {
        return Err("contract violation");
    }
    Ok(())
}

fn bounds_project_identity(value: &ProjectIdentity) -> Result<(), &'static str> {
    bounded(&value.project_id, 1, 64)?;
    bounded(&value.name, 1, 128)?;
    bounded_u32(value.schema_version, 1, 65535)?;
    Ok(())
}

fn bounds_document_identity(value: &DocumentIdentity) -> Result<(), &'static str> {
    bounded(&value.relative_path, 1, 260)?;
    bounded(&value.document_key, 1, 260)?;
    Ok(())
}

fn bounds_file_metadata(value: &FileMetadata) -> Result<(), &'static str> {
    bounded(&value.relative_path, 1, 260)?;
    bounded_u64(value.size, 0, 9007199254740991)?;
    if let Some(item) = &value.modified_utc {
        bounded(item, 20, 64)?;
    }
    Ok(())
}

fn bounds_conflict_result(value: &ConflictResult) -> Result<(), &'static str> {
    bounded(&value.relative_path, 1, 260)?;
    if let Some(item) = &value.on_disk_revision {
        shaped(item, 71, 71, "mvxrev-", "0123456789abcdef")?;
    }
    if let Some(item) = &value.detail {
        bounded(item, 0, 512)?;
    }
    Ok(())
}

fn bounds_recovery_metadata(value: &RecoveryMetadata) -> Result<(), &'static str> {
    bounded(&value.buffer_id, 1, 64)?;
    bounded(&value.relative_path, 1, 260)?;
    shaped(&value.revision, 71, 71, "mvxrev-", "0123456789abcdef")?;
    bounded(&value.saved_utc, 20, 64)?;
    Ok(())
}

fn bounds_editor_position(value: &EditorPosition) -> Result<(), &'static str> {
    bounded(&value.document_key, 1, 260)?;
    bounded_u32(value.line, 1, 1000000)?;
    bounded_u32(value.column, 1, 100000)?;
    if let Some(item) = value.selection_line {
        bounded_u32(item, 1, 1000000)?;
    }
    if let Some(item) = value.selection_column {
        bounded_u32(item, 1, 100000)?;
    }
    Ok(())
}

fn bounds_editor_group(value: &EditorGroup) -> Result<(), &'static str> {
    for item in &value.tabs {
        bounds_document_identity(item)?;
    }
    if let Some(item) = &value.active_tab_key {
        bounded(item, 1, 260)?;
    }
    Ok(())
}

fn bounds_editor_view_state(value: &EditorViewState) -> Result<(), &'static str> {
    bounded(&value.document_key, 1, 260)?;
    bounded(&value.group_id, 1, 64)?;
    bounded(&value.state, 2, 16384)?;
    Ok(())
}

fn bounds_search_request(value: &SearchRequest) -> Result<(), &'static str> {
    bounded(&value.pattern, 1, 256)?;
    bounded_u32(value.max_results, 1, 10000)?;
    bounded_u32(value.max_file_bytes, 1, 1073741824)?;
    Ok(())
}

fn bounds_search_match(value: &SearchMatch) -> Result<(), &'static str> {
    bounded(&value.relative_path, 1, 260)?;
    bounded_u32(value.line, 1, 10000000)?;
    bounded_u32(value.column, 1, 1000000)?;
    bounded_u32(value.length, 1, 10000)?;
    if let Some(item) = &value.preview {
        bounded(item, 0, 200)?;
    }
    Ok(())
}

fn bounds_search_result(value: &SearchResult) -> Result<(), &'static str> {
    for item in &value.matches {
        bounds_search_match(item)?;
    }
    bounded_u32(value.files_searched, 0, 1000000)?;
    Ok(())
}

fn bounds_layout_state(value: &LayoutState) -> Result<(), &'static str> {
    if let Some(item) = value.sidebar_width {
        bounded_u32(item, 100, 4000)?;
    }
    if let Some(item) = value.bottom_panel_height {
        bounded_u32(item, 0, 4000)?;
    }
    for item in &value.open_tabs {
        bounds_document_identity(item)?;
    }
    if let Some(item) = &value.active_tab_key {
        bounded(item, 1, 260)?;
    }
    if let Some(items) = &value.editor_positions {
        for item in items {
            bounds_editor_position(item)?;
        }
    }
    if let Some(items) = &value.editor_groups {
        for item in items {
            bounds_editor_group(item)?;
        }
    }
    if let Some(items) = &value.editor_view_states {
        for item in items {
            bounds_editor_view_state(item)?;
        }
    }
    Ok(())
}

fn bounds_create_project_request(value: &CreateProjectRequest) -> Result<(), &'static str> {
    bounded(&value.name, 1, 128)?;
    if let Some(item) = &value.source_dir {
        bounded(item, 1, 260)?;
    }
    Ok(())
}

fn bounds_create_project_result(value: &CreateProjectResult) -> Result<(), &'static str> {
    bounds_project_identity(&value.project)?;
    bounded(&value.manifest_path, 1, 260)?;
    Ok(())
}

fn bounds_open_project_request(value: &OpenProjectRequest) -> Result<(), &'static str> {
    bounded(&value.manifest_path, 1, 260)?;
    Ok(())
}

fn bounds_access_grant_request(value: &AccessGrantRequest) -> Result<(), &'static str> {
    bounded_u32(value.hours, 1, 8)?;
    Ok(())
}

fn bounds_open_project_result(value: &OpenProjectResult) -> Result<(), &'static str> {
    bounds_project_identity(&value.project)?;
    bounded(&value.source_dir, 1, 260)?;
    Ok(())
}
