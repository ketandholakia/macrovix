// Generated from contracts/language.schema.json; run pnpm generate:language.

use serde::{Deserialize, Serialize};

pub const LANGUAGE_PROTOCOL_MAJOR: u16 = 1;
pub const LANGUAGE_PROTOCOL_MINOR: u16 = 0;

pub type DocumentKey = String;

pub type RelativePath = String;

pub type BufferVersion = u32;

pub type RequestId = String;

pub type Line = u32;

pub type Column = u32;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceSpan {
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: u32,
    pub end_column: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiagnosticSeverity {
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "warning")]
    Warning,
    #[serde(rename = "information")]
    Information,
    #[serde(rename = "hint")]
    Hint,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Diagnostic {
    pub severity: String,
    pub code: String,
    pub message: String,
    pub span: SourceSpan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SymbolKind {
    #[serde(rename = "module")]
    Module,
    #[serde(rename = "class")]
    Class,
    #[serde(rename = "procedure")]
    Procedure,
    #[serde(rename = "function")]
    Function,
    #[serde(rename = "property-get")]
    PropertyGet,
    #[serde(rename = "property-let")]
    PropertyLet,
    #[serde(rename = "property-set")]
    PropertySet,
    #[serde(rename = "variable")]
    Variable,
    #[serde(rename = "constant")]
    Constant,
    #[serde(rename = "type")]
    Type,
    #[serde(rename = "enum")]
    Enum,
    #[serde(rename = "enum-member")]
    EnumMember,
    #[serde(rename = "parameter")]
    Parameter,
    #[serde(rename = "event")]
    Event,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Symbol {
    pub name: String,
    pub kind: String,
    pub span: SourceSpan,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompletionItem {
    pub label: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub insert_text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Provenance {
    #[serde(rename = "static-analysis")]
    StaticAnalysis,
    #[serde(rename = "inferred")]
    Inferred,
    #[serde(rename = "recorded-evidence")]
    RecordedEvidence,
    #[serde(rename = "unresolved")]
    Unresolved,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnalyzeRequest {
    pub request_id: String,
    pub document_key: String,
    pub buffer_version: u32,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnalyzeResult {
    pub request_id: String,
    pub document_key: String,
    pub buffer_version: u32,
    pub diagnostics: Vec<Diagnostic>,
    pub symbols: Vec<Symbol>,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompletionRequest {
    pub request_id: String,
    pub document_key: String,
    pub buffer_version: u32,
    pub text: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompletionResult {
    pub request_id: String,
    pub buffer_version: u32,
    pub items: Vec<CompletionItem>,
    pub provenance: String,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HoverRequest {
    pub request_id: String,
    pub document_key: String,
    pub buffer_version: u32,
    pub text: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HoverResult {
    pub request_id: String,
    pub buffer_version: u32,
    pub contents: String,
    pub provenance: String,
}

pub type ParameterIndex = u32;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignatureParameter {
    pub label: String,
    pub name: String,
    pub by_ref: bool,
    pub is_optional: bool,
    pub is_param_array: bool,
    pub is_array: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignatureInformation {
    pub name: String,
    pub kind: String,
    pub label: String,
    pub parameters: Vec<SignatureParameter>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignatureHelpRequest {
    pub request_id: String,
    pub document_key: String,
    pub buffer_version: u32,
    pub text: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignatureHelpResult {
    pub request_id: String,
    pub buffer_version: u32,
    pub signatures: Vec<SignatureInformation>,
    pub active_signature: u32,
    pub active_parameter: u32,
    pub ambiguous: bool,
    pub provenance: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceSymbolsRequest {
    pub request_id: String,
    pub buffer_version: u32,
    pub query: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceSymbol {
    pub name: String,
    pub kind: String,
    pub span: SourceSpan,
    pub container: String,
    pub module_path: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceSymbolsResult {
    pub request_id: String,
    pub buffer_version: u32,
    pub generation: u32,
    pub symbols: Vec<WorkspaceSymbol>,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameImpactRequest {
    pub workspace_id: String,
    pub relative_path: String,
    pub symbol_name: String,
    pub declaration_line: u32,
    pub declaration_column: u32,
    pub index_generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenameImpactStatus {
    #[serde(rename = "available")]
    Available,
    #[serde(rename = "stale")]
    Stale,
    #[serde(rename = "unsupported")]
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameImpactDeclaration {
    pub relative_path: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameImpactSite {
    pub relative_path: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameImpactResult {
    pub status: String,
    pub workspace_id: String,
    pub index_generation: u64,
    pub declaration: RenameImpactDeclaration,
    pub candidate_sites: Vec<RenameImpactSite>,
    pub truncated: bool,
    pub analysis_note: String,
}

pub const LANGUAGE_TYPES: &[&str] = &[
    "DocumentKey",
    "RelativePath",
    "BufferVersion",
    "RequestId",
    "Line",
    "Column",
    "SourceSpan",
    "DiagnosticSeverity",
    "Diagnostic",
    "SymbolKind",
    "Symbol",
    "CompletionItem",
    "Provenance",
    "AnalyzeRequest",
    "AnalyzeResult",
    "CompletionRequest",
    "CompletionResult",
    "HoverRequest",
    "HoverResult",
    "ParameterIndex",
    "SignatureParameter",
    "SignatureInformation",
    "SignatureHelpRequest",
    "SignatureHelpResult",
    "WorkspaceSymbolsRequest",
    "WorkspaceSymbolsResult",
    "RenameImpactRequest",
    "RenameImpactStatus",
    "RenameImpactDeclaration",
    "RenameImpactSite",
    "RenameImpactResult",
];

pub fn is_known_language_type(type_: &str) -> bool {
    LANGUAGE_TYPES.contains(&type_)
}

pub fn check_language_value(type_: &str, value: &serde_json::Value) -> Result<(), &'static str> {
    match type_ {
        "DocumentKey" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 260, "", ""))
            .map(drop),
        "RelativePath" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 260, "", ""))
            .map(drop),
        "BufferVersion" => parse::<u32>(value)
            .and_then(|parsed| bounded_u32(parsed, 0, 4294967295))
            .map(drop),
        "RequestId" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 64, "", ""))
            .map(drop),
        "Line" => parse::<u32>(value)
            .and_then(|parsed| bounded_u32(parsed, 1, 1000000))
            .map(drop),
        "Column" => parse::<u32>(value)
            .and_then(|parsed| bounded_u32(parsed, 0, 100000))
            .map(drop),
        "SourceSpan" => {
            let parsed = object::<SourceSpan>(value)?;
            bounds_source_span(&parsed)
        }
        "DiagnosticSeverity" => parse::<DiagnosticSeverity>(value).map(drop),
        "Diagnostic" => {
            let parsed = object::<Diagnostic>(value)?;
            bounds_diagnostic(&parsed)
        }
        "SymbolKind" => parse::<SymbolKind>(value).map(drop),
        "Symbol" => {
            let parsed = object::<Symbol>(value)?;
            bounds_symbol(&parsed)
        }
        "CompletionItem" => {
            let parsed = object::<CompletionItem>(value)?;
            bounds_completion_item(&parsed)
        }
        "Provenance" => parse::<Provenance>(value).map(drop),
        "AnalyzeRequest" => {
            let parsed = object::<AnalyzeRequest>(value)?;
            bounds_analyze_request(&parsed)
        }
        "AnalyzeResult" => {
            let parsed = object::<AnalyzeResult>(value)?;
            bounds_analyze_result(&parsed)
        }
        "CompletionRequest" => {
            let parsed = object::<CompletionRequest>(value)?;
            bounds_completion_request(&parsed)
        }
        "CompletionResult" => {
            let parsed = object::<CompletionResult>(value)?;
            bounds_completion_result(&parsed)
        }
        "HoverRequest" => {
            let parsed = object::<HoverRequest>(value)?;
            bounds_hover_request(&parsed)
        }
        "HoverResult" => {
            let parsed = object::<HoverResult>(value)?;
            bounds_hover_result(&parsed)
        }
        "ParameterIndex" => parse::<u32>(value)
            .and_then(|parsed| bounded_u32(parsed, 0, 255))
            .map(drop),
        "SignatureParameter" => {
            let parsed = object::<SignatureParameter>(value)?;
            bounds_signature_parameter(&parsed)
        }
        "SignatureInformation" => {
            let parsed = object::<SignatureInformation>(value)?;
            bounds_signature_information(&parsed)
        }
        "SignatureHelpRequest" => {
            let parsed = object::<SignatureHelpRequest>(value)?;
            bounds_signature_help_request(&parsed)
        }
        "SignatureHelpResult" => {
            let parsed = object::<SignatureHelpResult>(value)?;
            bounds_signature_help_result(&parsed)
        }
        "WorkspaceSymbolsRequest" => {
            let parsed = object::<WorkspaceSymbolsRequest>(value)?;
            bounds_workspace_symbols_request(&parsed)
        }
        "WorkspaceSymbolsResult" => {
            let parsed = object::<WorkspaceSymbolsResult>(value)?;
            bounds_workspace_symbols_result(&parsed)
        }
        "RenameImpactRequest" => {
            let parsed = object::<RenameImpactRequest>(value)?;
            bounds_rename_impact_request(&parsed)
        }
        "RenameImpactStatus" => parse::<RenameImpactStatus>(value).map(drop),
        "RenameImpactDeclaration" => {
            let parsed = object::<RenameImpactDeclaration>(value)?;
            bounds_rename_impact_declaration(&parsed)
        }
        "RenameImpactSite" => {
            let parsed = object::<RenameImpactSite>(value)?;
            bounds_rename_impact_site(&parsed)
        }
        "RenameImpactResult" => {
            let parsed = object::<RenameImpactResult>(value)?;
            bounds_rename_impact_result(&parsed)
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

#[allow(dead_code)]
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

fn bounds_source_span(value: &SourceSpan) -> Result<(), &'static str> {
    bounded_u32(value.start_line, 1, 1000000)?;
    bounded_u32(value.start_column, 0, 100000)?;
    bounded_u32(value.end_line, 1, 1000000)?;
    bounded_u32(value.end_column, 0, 100000)?;
    Ok(())
}

fn bounds_diagnostic(value: &Diagnostic) -> Result<(), &'static str> {
    bounded(&value.code, 1, 32)?;
    bounded(&value.message, 1, 512)?;
    bounds_source_span(&value.span)?;
    Ok(())
}

fn bounds_symbol(value: &Symbol) -> Result<(), &'static str> {
    bounded(&value.name, 1, 255)?;
    bounds_source_span(&value.span)?;
    if let Some(item) = &value.container {
        bounded(item, 1, 255)?;
    }
    Ok(())
}

fn bounds_completion_item(value: &CompletionItem) -> Result<(), &'static str> {
    bounded(&value.label, 1, 255)?;
    bounded(&value.kind, 1, 32)?;
    if let Some(item) = &value.detail {
        bounded(item, 0, 512)?;
    }
    bounded(&value.insert_text, 1, 255)?;
    Ok(())
}

fn bounds_analyze_request(value: &AnalyzeRequest) -> Result<(), &'static str> {
    bounded(&value.request_id, 1, 64)?;
    bounded(&value.document_key, 1, 260)?;
    bounded_u32(value.buffer_version, 0, 4294967295)?;
    bounded(&value.text, 0, 2097152)?;
    Ok(())
}

fn bounds_analyze_result(value: &AnalyzeResult) -> Result<(), &'static str> {
    bounded(&value.request_id, 1, 64)?;
    bounded(&value.document_key, 1, 260)?;
    bounded_u32(value.buffer_version, 0, 4294967295)?;
    for item in &value.diagnostics {
        bounds_diagnostic(item)?;
    }
    for item in &value.symbols {
        bounds_symbol(item)?;
    }
    Ok(())
}

fn bounds_completion_request(value: &CompletionRequest) -> Result<(), &'static str> {
    bounded(&value.request_id, 1, 64)?;
    bounded(&value.document_key, 1, 260)?;
    bounded_u32(value.buffer_version, 0, 4294967295)?;
    bounded(&value.text, 0, 2097152)?;
    bounded_u32(value.line, 1, 1000000)?;
    bounded_u32(value.column, 0, 100000)?;
    Ok(())
}

fn bounds_completion_result(value: &CompletionResult) -> Result<(), &'static str> {
    bounded(&value.request_id, 1, 64)?;
    bounded_u32(value.buffer_version, 0, 4294967295)?;
    for item in &value.items {
        bounds_completion_item(item)?;
    }
    Ok(())
}

fn bounds_hover_request(value: &HoverRequest) -> Result<(), &'static str> {
    bounded(&value.request_id, 1, 64)?;
    bounded(&value.document_key, 1, 260)?;
    bounded_u32(value.buffer_version, 0, 4294967295)?;
    bounded(&value.text, 0, 2097152)?;
    bounded_u32(value.line, 1, 1000000)?;
    bounded_u32(value.column, 0, 100000)?;
    Ok(())
}

fn bounds_hover_result(value: &HoverResult) -> Result<(), &'static str> {
    bounded(&value.request_id, 1, 64)?;
    bounded_u32(value.buffer_version, 0, 4294967295)?;
    bounded(&value.contents, 0, 2048)?;
    Ok(())
}

fn bounds_signature_parameter(value: &SignatureParameter) -> Result<(), &'static str> {
    bounded(&value.label, 1, 255)?;
    bounded(&value.name, 1, 255)?;
    if let Some(item) = &value.type_text {
        bounded(item, 0, 255)?;
    }
    if let Some(item) = &value.default_value {
        bounded(item, 0, 255)?;
    }
    Ok(())
}

fn bounds_signature_information(value: &SignatureInformation) -> Result<(), &'static str> {
    bounded(&value.name, 1, 255)?;
    bounded(&value.kind, 1, 32)?;
    bounded(&value.label, 1, 512)?;
    for item in &value.parameters {
        bounds_signature_parameter(item)?;
    }
    Ok(())
}

fn bounds_signature_help_request(value: &SignatureHelpRequest) -> Result<(), &'static str> {
    bounded(&value.request_id, 1, 64)?;
    bounded(&value.document_key, 1, 260)?;
    bounded_u32(value.buffer_version, 0, 4294967295)?;
    bounded(&value.text, 0, 2097152)?;
    bounded_u32(value.line, 1, 1000000)?;
    bounded_u32(value.column, 0, 100000)?;
    Ok(())
}

fn bounds_signature_help_result(value: &SignatureHelpResult) -> Result<(), &'static str> {
    bounded(&value.request_id, 1, 64)?;
    bounded_u32(value.buffer_version, 0, 4294967295)?;
    for item in &value.signatures {
        bounds_signature_information(item)?;
    }
    bounded_u32(value.active_signature, 0, 255)?;
    bounded_u32(value.active_parameter, 0, 255)?;
    Ok(())
}

fn bounds_workspace_symbols_request(value: &WorkspaceSymbolsRequest) -> Result<(), &'static str> {
    bounded(&value.request_id, 1, 64)?;
    bounded_u32(value.buffer_version, 0, 4294967295)?;
    bounded(&value.query, 0, 64)?;
    Ok(())
}

fn bounds_workspace_symbol(value: &WorkspaceSymbol) -> Result<(), &'static str> {
    bounded(&value.name, 1, 255)?;
    bounds_source_span(&value.span)?;
    bounded(&value.container, 1, 255)?;
    bounded(&value.module_path, 1, 260)?;
    bounded(&value.detail, 0, 512)?;
    Ok(())
}

fn bounds_workspace_symbols_result(value: &WorkspaceSymbolsResult) -> Result<(), &'static str> {
    bounded(&value.request_id, 1, 64)?;
    bounded_u32(value.buffer_version, 0, 4294967295)?;
    for item in &value.symbols {
        bounds_workspace_symbol(item)?;
    }
    Ok(())
}

fn bounds_rename_impact_request(value: &RenameImpactRequest) -> Result<(), &'static str> {
    bounded(&value.workspace_id, 1, 64)?;
    bounded(&value.relative_path, 1, 260)?;
    bounded(&value.symbol_name, 1, 255)?;
    bounded_u32(value.declaration_line, 1, 1000000)?;
    bounded_u32(value.declaration_column, 1, 100001)?;
    bounded_u64(value.index_generation, 0, 9007199254740991)?;
    Ok(())
}

fn bounds_rename_impact_declaration(value: &RenameImpactDeclaration) -> Result<(), &'static str> {
    bounded(&value.relative_path, 1, 260)?;
    bounded_u32(value.line, 1, 1000000)?;
    bounded_u32(value.column, 1, 100001)?;
    Ok(())
}

fn bounds_rename_impact_site(value: &RenameImpactSite) -> Result<(), &'static str> {
    bounded(&value.relative_path, 1, 260)?;
    bounded_u32(value.line, 1, 1000000)?;
    bounded_u32(value.column, 1, 100001)?;
    Ok(())
}

fn bounds_rename_impact_result(value: &RenameImpactResult) -> Result<(), &'static str> {
    bounded(&value.workspace_id, 1, 64)?;
    bounded_u64(value.index_generation, 0, 9007199254740991)?;
    bounds_rename_impact_declaration(&value.declaration)?;
    for item in &value.candidate_sites {
        bounds_rename_impact_site(item)?;
    }
    bounded(&value.analysis_note, 1, 240)?;
    Ok(())
}
