// Generated from contracts/language.schema.json; run pnpm generate:language.

export const LANGUAGE_PROTOCOL = { major: 1, minor: 0 } as const;

export type DocumentKey = string;
export function isDocumentKey(value: unknown): value is DocumentKey {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 260;
}

export type RelativePath = string;
export function isRelativePath(value: unknown): value is RelativePath {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 260;
}

export type BufferVersion = number;
export function isBufferVersion(value: unknown): value is BufferVersion {
  return typeof value === "number" && Number.isInteger(value) && value >= 0 && value <= 4294967295;
}

export type RequestId = string;
export function isRequestId(value: unknown): value is RequestId {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 64;
}

export type Line = number;
export function isLine(value: unknown): value is Line {
  return typeof value === "number" && Number.isInteger(value) && value >= 1 && value <= 1000000;
}

export type Column = number;
export function isColumn(value: unknown): value is Column {
  return typeof value === "number" && Number.isInteger(value) && value >= 0 && value <= 100000;
}

export interface SourceSpan {
  readonly startLine: Line;
  readonly startColumn: Column;
  readonly endLine: Line;
  readonly endColumn: Column;
}
export function isSourceSpan(value: unknown): value is SourceSpan {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["startLine","startColumn","endLine","endColumn"].includes(key))) return false;
  if (!(isLine(value.startLine))) return false;
  if (!(isColumn(value.startColumn))) return false;
  if (!(isLine(value.endLine))) return false;
  if (!(isColumn(value.endColumn))) return false;
  return true;
}

export type DiagnosticSeverity = "error" | "warning" | "information" | "hint";
export function isDiagnosticSeverity(value: unknown): value is DiagnosticSeverity {
  return value === "error" || value === "warning" || value === "information" || value === "hint";
}

export interface Diagnostic {
  readonly severity: DiagnosticSeverity;
  readonly code: string;
  readonly message: string;
  readonly span: SourceSpan;
}
export function isDiagnostic(value: unknown): value is Diagnostic {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["severity","code","message","span"].includes(key))) return false;
  if (!(isDiagnosticSeverity(value.severity))) return false;
  if (!(isStringLength(value.code, 1, 32))) return false;
  if (!(isStringLength(value.message, 1, 512))) return false;
  if (!(isSourceSpan(value.span))) return false;
  return true;
}

export type SymbolKind = "module" | "class" | "procedure" | "function" | "property-get" | "property-let" | "property-set" | "variable" | "constant" | "type" | "enum" | "enum-member" | "parameter" | "event";
export function isSymbolKind(value: unknown): value is SymbolKind {
  return value === "module" || value === "class" || value === "procedure" || value === "function" || value === "property-get" || value === "property-let" || value === "property-set" || value === "variable" || value === "constant" || value === "type" || value === "enum" || value === "enum-member" || value === "parameter" || value === "event";
}

export interface Symbol {
  readonly name: string;
  readonly kind: SymbolKind;
  readonly span: SourceSpan;
  readonly container?: string;
}
export function isSymbol(value: unknown): value is Symbol {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["name","kind","span","container"].includes(key))) return false;
  if (!(isStringLength(value.name, 1, 255))) return false;
  if (!(isSymbolKind(value.kind))) return false;
  if (!(isSourceSpan(value.span))) return false;
  if (value.container !== undefined && !(isStringLength(value.container, 1, 255))) return false;
  return true;
}

export interface CompletionItem {
  readonly label: string;
  readonly kind: string;
  readonly detail?: string;
  readonly insertText: string;
}
export function isCompletionItem(value: unknown): value is CompletionItem {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["label","kind","detail","insertText"].includes(key))) return false;
  if (!(isStringLength(value.label, 1, 255))) return false;
  if (!(isStringLength(value.kind, 1, 32))) return false;
  if (value.detail !== undefined && !(isStringLength(value.detail, 0, 512))) return false;
  if (!(isStringLength(value.insertText, 1, 255))) return false;
  return true;
}

export type Provenance = "static-analysis" | "inferred" | "recorded-evidence" | "unresolved";
export function isProvenance(value: unknown): value is Provenance {
  return value === "static-analysis" || value === "inferred" || value === "recorded-evidence" || value === "unresolved";
}

export interface AnalyzeRequest {
  readonly requestId: RequestId;
  readonly documentKey: DocumentKey;
  readonly bufferVersion: BufferVersion;
  readonly text: string;
}
export function isAnalyzeRequest(value: unknown): value is AnalyzeRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["requestId","documentKey","bufferVersion","text"].includes(key))) return false;
  if (!(isRequestId(value.requestId))) return false;
  if (!(isDocumentKey(value.documentKey))) return false;
  if (!(isBufferVersion(value.bufferVersion))) return false;
  if (!(isStringLength(value.text, 0, 2097152))) return false;
  return true;
}

export interface AnalyzeResult {
  readonly requestId: RequestId;
  readonly documentKey: DocumentKey;
  readonly bufferVersion: BufferVersion;
  readonly diagnostics: readonly Diagnostic[];
  readonly symbols: readonly Symbol[];
  readonly truncated: boolean;
}
export function isAnalyzeResult(value: unknown): value is AnalyzeResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["requestId","documentKey","bufferVersion","diagnostics","symbols","truncated"].includes(key))) return false;
  if (!(isRequestId(value.requestId))) return false;
  if (!(isDocumentKey(value.documentKey))) return false;
  if (!(isBufferVersion(value.bufferVersion))) return false;
  if (!(Array.isArray(value.diagnostics) && value.diagnostics.every(isDiagnostic))) return false;
  if (!(Array.isArray(value.symbols) && value.symbols.every(isSymbol))) return false;
  if (!(typeof value.truncated === "boolean")) return false;
  return true;
}

export interface CompletionRequest {
  readonly requestId: RequestId;
  readonly documentKey: DocumentKey;
  readonly bufferVersion: BufferVersion;
  readonly text: string;
  readonly line: Line;
  readonly column: Column;
}
export function isCompletionRequest(value: unknown): value is CompletionRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["requestId","documentKey","bufferVersion","text","line","column"].includes(key))) return false;
  if (!(isRequestId(value.requestId))) return false;
  if (!(isDocumentKey(value.documentKey))) return false;
  if (!(isBufferVersion(value.bufferVersion))) return false;
  if (!(isStringLength(value.text, 0, 2097152))) return false;
  if (!(isLine(value.line))) return false;
  if (!(isColumn(value.column))) return false;
  return true;
}

export interface CompletionResult {
  readonly requestId: RequestId;
  readonly bufferVersion: BufferVersion;
  readonly items: readonly CompletionItem[];
  readonly provenance: Provenance;
  readonly truncated: boolean;
}
export function isCompletionResult(value: unknown): value is CompletionResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["requestId","bufferVersion","items","provenance","truncated"].includes(key))) return false;
  if (!(isRequestId(value.requestId))) return false;
  if (!(isBufferVersion(value.bufferVersion))) return false;
  if (!(Array.isArray(value.items) && value.items.every(isCompletionItem))) return false;
  if (!(isProvenance(value.provenance))) return false;
  if (!(typeof value.truncated === "boolean")) return false;
  return true;
}

export interface HoverRequest {
  readonly requestId: RequestId;
  readonly documentKey: DocumentKey;
  readonly bufferVersion: BufferVersion;
  readonly text: string;
  readonly line: Line;
  readonly column: Column;
}
export function isHoverRequest(value: unknown): value is HoverRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["requestId","documentKey","bufferVersion","text","line","column"].includes(key))) return false;
  if (!(isRequestId(value.requestId))) return false;
  if (!(isDocumentKey(value.documentKey))) return false;
  if (!(isBufferVersion(value.bufferVersion))) return false;
  if (!(isStringLength(value.text, 0, 2097152))) return false;
  if (!(isLine(value.line))) return false;
  if (!(isColumn(value.column))) return false;
  return true;
}

export interface HoverResult {
  readonly requestId: RequestId;
  readonly bufferVersion: BufferVersion;
  readonly contents: string;
  readonly provenance: Provenance;
}
export function isHoverResult(value: unknown): value is HoverResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["requestId","bufferVersion","contents","provenance"].includes(key))) return false;
  if (!(isRequestId(value.requestId))) return false;
  if (!(isBufferVersion(value.bufferVersion))) return false;
  if (!(isStringLength(value.contents, 0, 2048))) return false;
  if (!(isProvenance(value.provenance))) return false;
  return true;
}

export type ParameterIndex = number;
export function isParameterIndex(value: unknown): value is ParameterIndex {
  return typeof value === "number" && Number.isInteger(value) && value >= 0 && value <= 255;
}

export interface SignatureParameter {
  readonly label: string;
  readonly name: string;
  readonly byRef: boolean;
  readonly isOptional: boolean;
  readonly isParamArray: boolean;
  readonly isArray: boolean;
  readonly typeText?: string;
  readonly defaultValue?: string;
}
export function isSignatureParameter(value: unknown): value is SignatureParameter {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["label","name","byRef","isOptional","isParamArray","isArray","typeText","defaultValue"].includes(key))) return false;
  if (!(isStringLength(value.label, 1, 255))) return false;
  if (!(isStringLength(value.name, 1, 255))) return false;
  if (!(typeof value.byRef === "boolean")) return false;
  if (!(typeof value.isOptional === "boolean")) return false;
  if (!(typeof value.isParamArray === "boolean")) return false;
  if (!(typeof value.isArray === "boolean")) return false;
  if (value.typeText !== undefined && !(isStringLength(value.typeText, 0, 255))) return false;
  if (value.defaultValue !== undefined && !(isStringLength(value.defaultValue, 0, 255))) return false;
  return true;
}

export interface SignatureInformation {
  readonly name: string;
  readonly kind: string;
  readonly label: string;
  readonly parameters: readonly SignatureParameter[];
}
export function isSignatureInformation(value: unknown): value is SignatureInformation {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["name","kind","label","parameters"].includes(key))) return false;
  if (!(isStringLength(value.name, 1, 255))) return false;
  if (!(isStringLength(value.kind, 1, 32))) return false;
  if (!(isStringLength(value.label, 1, 512))) return false;
  if (!(Array.isArray(value.parameters) && value.parameters.every(isSignatureParameter))) return false;
  return true;
}

export interface SignatureHelpRequest {
  readonly requestId: RequestId;
  readonly documentKey: DocumentKey;
  readonly bufferVersion: BufferVersion;
  readonly text: string;
  readonly line: Line;
  readonly column: Column;
}
export function isSignatureHelpRequest(value: unknown): value is SignatureHelpRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["requestId","documentKey","bufferVersion","text","line","column"].includes(key))) return false;
  if (!(isRequestId(value.requestId))) return false;
  if (!(isDocumentKey(value.documentKey))) return false;
  if (!(isBufferVersion(value.bufferVersion))) return false;
  if (!(isStringLength(value.text, 0, 2097152))) return false;
  if (!(isLine(value.line))) return false;
  if (!(isColumn(value.column))) return false;
  return true;
}

export interface SignatureHelpResult {
  readonly requestId: RequestId;
  readonly bufferVersion: BufferVersion;
  readonly signatures: readonly SignatureInformation[];
  readonly activeSignature: ParameterIndex;
  readonly activeParameter: ParameterIndex;
  readonly ambiguous: boolean;
  readonly provenance: Provenance;
}
export function isSignatureHelpResult(value: unknown): value is SignatureHelpResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["requestId","bufferVersion","signatures","activeSignature","activeParameter","ambiguous","provenance"].includes(key))) return false;
  if (!(isRequestId(value.requestId))) return false;
  if (!(isBufferVersion(value.bufferVersion))) return false;
  if (!(Array.isArray(value.signatures) && value.signatures.every(isSignatureInformation))) return false;
  if (!(isParameterIndex(value.activeSignature))) return false;
  if (!(isParameterIndex(value.activeParameter))) return false;
  if (!(typeof value.ambiguous === "boolean")) return false;
  if (!(isProvenance(value.provenance))) return false;
  return true;
}

export interface WorkspaceSymbolsRequest {
  readonly requestId: RequestId;
  readonly bufferVersion: BufferVersion;
  readonly query: string;
}
export function isWorkspaceSymbolsRequest(value: unknown): value is WorkspaceSymbolsRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["requestId","bufferVersion","query"].includes(key))) return false;
  if (!(isRequestId(value.requestId))) return false;
  if (!(isBufferVersion(value.bufferVersion))) return false;
  if (!(isStringLength(value.query, 0, 64))) return false;
  return true;
}

export interface WorkspaceSymbol {
  readonly name: string;
  readonly kind: SymbolKind;
  readonly span: SourceSpan;
  readonly container: string;
  readonly modulePath: RelativePath;
  readonly detail: string;
}
export function isWorkspaceSymbol(value: unknown): value is WorkspaceSymbol {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["name","kind","span","container","modulePath","detail"].includes(key))) return false;
  if (!(isStringLength(value.name, 1, 255))) return false;
  if (!(isSymbolKind(value.kind))) return false;
  if (!(isSourceSpan(value.span))) return false;
  if (!(isStringLength(value.container, 1, 255))) return false;
  if (!(isRelativePath(value.modulePath))) return false;
  if (!(isStringLength(value.detail, 0, 512))) return false;
  return true;
}

export interface WorkspaceSymbolsResult {
  readonly requestId: RequestId;
  readonly bufferVersion: BufferVersion;
  readonly generation: number;
  readonly symbols: readonly WorkspaceSymbol[];
  readonly truncated: boolean;
}
export function isWorkspaceSymbolsResult(value: unknown): value is WorkspaceSymbolsResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["requestId","bufferVersion","generation","symbols","truncated"].includes(key))) return false;
  if (!(isRequestId(value.requestId))) return false;
  if (!(isBufferVersion(value.bufferVersion))) return false;
  if (!(isIntegerIn(value.generation, 0, 4294967295))) return false;
  if (!(Array.isArray(value.symbols) && value.symbols.every(isWorkspaceSymbol))) return false;
  if (!(typeof value.truncated === "boolean")) return false;
  return true;
}

export interface RenameImpactRequest {
  readonly workspaceId: string;
  readonly relativePath: RelativePath;
  readonly symbolName: string;
  readonly declarationLine: Line;
  readonly declarationColumn: number;
  readonly indexGeneration: number;
}
export function isRenameImpactRequest(value: unknown): value is RenameImpactRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["workspaceId","relativePath","symbolName","declarationLine","declarationColumn","indexGeneration"].includes(key))) return false;
  if (!(isStringLength(value.workspaceId, 1, 64))) return false;
  if (!(isRelativePath(value.relativePath))) return false;
  if (!(isStringLength(value.symbolName, 1, 255))) return false;
  if (!(isLine(value.declarationLine))) return false;
  if (!(isIntegerIn(value.declarationColumn, 1, 100001))) return false;
  if (!(isIntegerIn(value.indexGeneration, 0, 9007199254740991))) return false;
  return true;
}

export type RenameImpactStatus = "available" | "stale" | "unsupported";
export function isRenameImpactStatus(value: unknown): value is RenameImpactStatus {
  return value === "available" || value === "stale" || value === "unsupported";
}

export interface RenameImpactDeclaration {
  readonly relativePath: RelativePath;
  readonly line: Line;
  readonly column: number;
}
export function isRenameImpactDeclaration(value: unknown): value is RenameImpactDeclaration {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["relativePath","line","column"].includes(key))) return false;
  if (!(isRelativePath(value.relativePath))) return false;
  if (!(isLine(value.line))) return false;
  if (!(isIntegerIn(value.column, 1, 100001))) return false;
  return true;
}

export interface RenameImpactSite {
  readonly relativePath: RelativePath;
  readonly line: Line;
  readonly column: number;
}
export function isRenameImpactSite(value: unknown): value is RenameImpactSite {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["relativePath","line","column"].includes(key))) return false;
  if (!(isRelativePath(value.relativePath))) return false;
  if (!(isLine(value.line))) return false;
  if (!(isIntegerIn(value.column, 1, 100001))) return false;
  return true;
}

export interface RenameImpactResult {
  readonly status: RenameImpactStatus;
  readonly workspaceId: string;
  readonly indexGeneration: number;
  readonly declaration: RenameImpactDeclaration;
  readonly candidateSites: readonly RenameImpactSite[];
  readonly truncated: boolean;
  readonly analysisNote: string;
}
export function isRenameImpactResult(value: unknown): value is RenameImpactResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["status","workspaceId","indexGeneration","declaration","candidateSites","truncated","analysisNote"].includes(key))) return false;
  if (!(isRenameImpactStatus(value.status))) return false;
  if (!(isStringLength(value.workspaceId, 1, 64))) return false;
  if (!(isIntegerIn(value.indexGeneration, 0, 9007199254740991))) return false;
  if (!(isRenameImpactDeclaration(value.declaration))) return false;
  if (!(Array.isArray(value.candidateSites) && value.candidateSites.every(isRenameImpactSite))) return false;
  if (!(typeof value.truncated === "boolean")) return false;
  if (!(isStringLength(value.analysisNote, 1, 240))) return false;
  return true;
}

export const LANGUAGE_TYPES = [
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
] as const;

export type LanguageType = (typeof LANGUAGE_TYPES)[number];

export function isKnownLanguageType(type: string): type is LanguageType {
  return (LANGUAGE_TYPES as readonly string[]).includes(type);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isStringLength(value: unknown, minimum: number, maximum: number): value is string {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= minimum && length <= maximum;
}

function isShapedString(
  value: unknown,
  minimum: number,
  maximum: number,
  prefix: string,
  tailCharset: string,
): boolean {
  if (!isStringLength(value, minimum, maximum)) return false;
  if (!value.startsWith(prefix)) return false;
  return [...value.slice(prefix.length)].every((character) => tailCharset.includes(character));
}

function isIntegerIn(value: unknown, minimum: number, maximum: number): boolean {
  return typeof value === "number" && Number.isInteger(value) && value >= minimum && value <= maximum;
}

export function checkWorkbenchValue(type: LanguageType, value: unknown): boolean {
  switch (type) {
    case "DocumentKey": return isDocumentKey(value);
    case "RelativePath": return isRelativePath(value);
    case "BufferVersion": return isBufferVersion(value);
    case "RequestId": return isRequestId(value);
    case "Line": return isLine(value);
    case "Column": return isColumn(value);
    case "SourceSpan": return isSourceSpan(value);
    case "DiagnosticSeverity": return isDiagnosticSeverity(value);
    case "Diagnostic": return isDiagnostic(value);
    case "SymbolKind": return isSymbolKind(value);
    case "Symbol": return isSymbol(value);
    case "CompletionItem": return isCompletionItem(value);
    case "Provenance": return isProvenance(value);
    case "AnalyzeRequest": return isAnalyzeRequest(value);
    case "AnalyzeResult": return isAnalyzeResult(value);
    case "CompletionRequest": return isCompletionRequest(value);
    case "CompletionResult": return isCompletionResult(value);
    case "HoverRequest": return isHoverRequest(value);
    case "HoverResult": return isHoverResult(value);
    case "ParameterIndex": return isParameterIndex(value);
    case "SignatureParameter": return isSignatureParameter(value);
    case "SignatureInformation": return isSignatureInformation(value);
    case "SignatureHelpRequest": return isSignatureHelpRequest(value);
    case "SignatureHelpResult": return isSignatureHelpResult(value);
    case "WorkspaceSymbolsRequest": return isWorkspaceSymbolsRequest(value);
    case "WorkspaceSymbolsResult": return isWorkspaceSymbolsResult(value);
    case "RenameImpactRequest": return isRenameImpactRequest(value);
    case "RenameImpactStatus": return isRenameImpactStatus(value);
    case "RenameImpactDeclaration": return isRenameImpactDeclaration(value);
    case "RenameImpactSite": return isRenameImpactSite(value);
    case "RenameImpactResult": return isRenameImpactResult(value);
    default: return false;
  }
}
