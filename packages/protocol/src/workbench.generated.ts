// Generated from contracts/workbench.schema.json; run pnpm generate:workbench.

export const WORKBENCH_PROTOCOL = { major: 1, minor: 0 } as const;

export type RelativePath = string;
export function isRelativePath(value: unknown): value is RelativePath {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 260;
}

export type DocumentKey = string;
export function isDocumentKey(value: unknown): value is DocumentKey {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 260;
}

export type ProjectId = string;
export function isProjectId(value: unknown): value is ProjectId {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 64;
}

export type ProjectName = string;
export function isProjectName(value: unknown): value is ProjectName {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 128;
}

export type SchemaVersion = number;
export function isSchemaVersion(value: unknown): value is SchemaVersion {
  return typeof value === "number" && Number.isInteger(value) && value >= 1 && value <= 65535;
}

export type Revision = string;
export function isRevision(value: unknown): value is Revision {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  if (length < 71 || length > 71) return false;
  if (!value.startsWith("mvxrev-")) return false;
  return [...value.slice("mvxrev-".length)].every((character) => "0123456789abcdef".includes(character));
}

export type UtcTimestamp = string;
export function isUtcTimestamp(value: unknown): value is UtcTimestamp {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 20 && length <= 64;
}

export type EncodingKind = "utf-8" | "utf-8-bom" | "windows-1252" | "undetermined";
export function isEncodingKind(value: unknown): value is EncodingKind {
  return value === "utf-8" || value === "utf-8-bom" || value === "windows-1252" || value === "undetermined";
}

export type LineEndingKind = "lf" | "crlf" | "mixed" | "undetermined";
export function isLineEndingKind(value: unknown): value is LineEndingKind {
  return value === "lf" || value === "crlf" || value === "mixed" || value === "undetermined";
}

export type ConflictKind = "external-modification" | "missing-on-disk" | "locked" | "none";
export function isConflictKind(value: unknown): value is ConflictKind {
  return value === "external-modification" || value === "missing-on-disk" || value === "locked" || value === "none";
}

export type ProjectTemplate = "vba-module";
export function isProjectTemplate(value: unknown): value is ProjectTemplate {
  return value === "vba-module";
}

export interface ProjectIdentity {
  readonly projectId: ProjectId;
  readonly name: ProjectName;
  readonly schemaVersion: SchemaVersion;
}
export function isProjectIdentity(value: unknown): value is ProjectIdentity {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["projectId","name","schemaVersion"].includes(key))) return false;
  if (!(isProjectId(value.projectId))) return false;
  if (!(isProjectName(value.name))) return false;
  if (!(isSchemaVersion(value.schemaVersion))) return false;
  return true;
}

export interface DocumentIdentity {
  readonly relativePath: RelativePath;
  readonly documentKey: DocumentKey;
}
export function isDocumentIdentity(value: unknown): value is DocumentIdentity {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["relativePath","documentKey"].includes(key))) return false;
  if (!(isRelativePath(value.relativePath))) return false;
  if (!(isDocumentKey(value.documentKey))) return false;
  return true;
}

export interface FileMetadata {
  readonly relativePath: RelativePath;
  readonly size: number;
  readonly modifiedUtc?: UtcTimestamp;
  readonly isDirectory: boolean;
  readonly isReadOnly: boolean;
}
export function isFileMetadata(value: unknown): value is FileMetadata {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["relativePath","size","modifiedUtc","isDirectory","isReadOnly"].includes(key))) return false;
  if (!(isRelativePath(value.relativePath))) return false;
  if (!(isIntegerIn(value.size, 0, 9007199254740991))) return false;
  if (value.modifiedUtc !== undefined && !(isUtcTimestamp(value.modifiedUtc))) return false;
  if (!(typeof value.isDirectory === "boolean")) return false;
  if (!(typeof value.isReadOnly === "boolean")) return false;
  return true;
}

export interface EncodingMetadata {
  readonly encoding: EncodingKind;
  readonly lineEnding: LineEndingKind;
  readonly hasBom: boolean;
}
export function isEncodingMetadata(value: unknown): value is EncodingMetadata {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["encoding","lineEnding","hasBom"].includes(key))) return false;
  if (!(isEncodingKind(value.encoding))) return false;
  if (!(isLineEndingKind(value.lineEnding))) return false;
  if (!(typeof value.hasBom === "boolean")) return false;
  return true;
}

export interface ConflictResult {
  readonly relativePath: RelativePath;
  readonly kind: ConflictKind;
  readonly onDiskRevision?: Revision;
  readonly detail?: string;
}
export function isConflictResult(value: unknown): value is ConflictResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["relativePath","kind","onDiskRevision","detail"].includes(key))) return false;
  if (!(isRelativePath(value.relativePath))) return false;
  if (!(isConflictKind(value.kind))) return false;
  if (value.onDiskRevision !== undefined && !(isRevision(value.onDiskRevision))) return false;
  if (value.detail !== undefined && !(isStringLength(value.detail, 0, 512))) return false;
  return true;
}

export interface RecoveryMetadata {
  readonly bufferId: string;
  readonly relativePath: RelativePath;
  readonly revision: Revision;
  readonly savedUtc: UtcTimestamp;
}
export function isRecoveryMetadata(value: unknown): value is RecoveryMetadata {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["bufferId","relativePath","revision","savedUtc"].includes(key))) return false;
  if (!(isStringLength(value.bufferId, 1, 64))) return false;
  if (!(isRelativePath(value.relativePath))) return false;
  if (!(isRevision(value.revision))) return false;
  if (!(isUtcTimestamp(value.savedUtc))) return false;
  return true;
}

export interface EditorPosition {
  readonly documentKey: DocumentKey;
  readonly line: number;
  readonly column: number;
  readonly selectionLine?: number;
  readonly selectionColumn?: number;
}
export function isEditorPosition(value: unknown): value is EditorPosition {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["documentKey","line","column","selectionLine","selectionColumn"].includes(key))) return false;
  if (!(isDocumentKey(value.documentKey))) return false;
  if (!(isIntegerIn(value.line, 1, 1000000))) return false;
  if (!(isIntegerIn(value.column, 1, 100000))) return false;
  if (value.selectionLine !== undefined && !(isIntegerIn(value.selectionLine, 1, 1000000))) return false;
  if (value.selectionColumn !== undefined && !(isIntegerIn(value.selectionColumn, 1, 100000))) return false;
  return true;
}

export interface EditorGroup {
  readonly tabs: readonly DocumentIdentity[];
  readonly activeTabKey?: DocumentKey;
}
export function isEditorGroup(value: unknown): value is EditorGroup {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["tabs","activeTabKey"].includes(key))) return false;
  if (!(Array.isArray(value.tabs) && value.tabs.every(isDocumentIdentity))) return false;
  if (value.activeTabKey !== undefined && !(isDocumentKey(value.activeTabKey))) return false;
  return true;
}

export interface EditorViewState {
  readonly documentKey: DocumentKey;
  readonly groupId: string;
  readonly state: string;
}
export function isEditorViewState(value: unknown): value is EditorViewState {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["documentKey","groupId","state"].includes(key))) return false;
  if (!(isDocumentKey(value.documentKey))) return false;
  if (!(isStringLength(value.groupId, 1, 64))) return false;
  if (!(isStringLength(value.state, 2, 16384))) return false;
  return true;
}

export interface SearchRequest {
  readonly pattern: string;
  readonly caseSensitive: boolean;
  readonly wholeWord: boolean;
  readonly regex: boolean;
  readonly maxResults: number;
  readonly maxFileBytes: number;
}
export function isSearchRequest(value: unknown): value is SearchRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["pattern","caseSensitive","wholeWord","regex","maxResults","maxFileBytes"].includes(key))) return false;
  if (!(isStringLength(value.pattern, 1, 256))) return false;
  if (!(typeof value.caseSensitive === "boolean")) return false;
  if (!(typeof value.wholeWord === "boolean")) return false;
  if (!(typeof value.regex === "boolean")) return false;
  if (!(isIntegerIn(value.maxResults, 1, 10000))) return false;
  if (!(isIntegerIn(value.maxFileBytes, 1, 1073741824))) return false;
  return true;
}

export interface SearchMatch {
  readonly relativePath: RelativePath;
  readonly line: number;
  readonly column: number;
  readonly length: number;
  readonly preview?: string;
}
export function isSearchMatch(value: unknown): value is SearchMatch {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["relativePath","line","column","length","preview"].includes(key))) return false;
  if (!(isRelativePath(value.relativePath))) return false;
  if (!(isIntegerIn(value.line, 1, 10000000))) return false;
  if (!(isIntegerIn(value.column, 1, 1000000))) return false;
  if (!(isIntegerIn(value.length, 1, 10000))) return false;
  if (value.preview !== undefined && !(isStringLength(value.preview, 0, 200))) return false;
  return true;
}

export interface SearchResult {
  readonly matches: readonly SearchMatch[];
  readonly truncated: boolean;
  readonly filesSearched: number;
}
export function isSearchResult(value: unknown): value is SearchResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["matches","truncated","filesSearched"].includes(key))) return false;
  if (!(Array.isArray(value.matches) && value.matches.every(isSearchMatch))) return false;
  if (!(typeof value.truncated === "boolean")) return false;
  if (!(isIntegerIn(value.filesSearched, 0, 1000000))) return false;
  return true;
}

export interface LayoutState {
  readonly sidebarWidth?: number;
  readonly bottomPanelHeight?: number;
  readonly openTabs: readonly DocumentIdentity[];
  readonly activeTabKey?: DocumentKey;
  readonly editorPositions?: readonly EditorPosition[];
  readonly editorGroups?: readonly EditorGroup[];
  readonly editorViewStates?: readonly EditorViewState[];
}
export function isLayoutState(value: unknown): value is LayoutState {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["sidebarWidth","bottomPanelHeight","openTabs","activeTabKey","editorPositions","editorGroups","editorViewStates"].includes(key))) return false;
  if (value.sidebarWidth !== undefined && !(isIntegerIn(value.sidebarWidth, 100, 4000))) return false;
  if (value.bottomPanelHeight !== undefined && !(isIntegerIn(value.bottomPanelHeight, 0, 4000))) return false;
  if (!(Array.isArray(value.openTabs) && value.openTabs.every(isDocumentIdentity))) return false;
  if (value.activeTabKey !== undefined && !(isDocumentKey(value.activeTabKey))) return false;
  if (value.editorPositions !== undefined && !(Array.isArray(value.editorPositions) && value.editorPositions.every(isEditorPosition))) return false;
  if (value.editorGroups !== undefined && !(Array.isArray(value.editorGroups) && value.editorGroups.every(isEditorGroup))) return false;
  if (value.editorViewStates !== undefined && !(Array.isArray(value.editorViewStates) && value.editorViewStates.every(isEditorViewState))) return false;
  return true;
}

export interface CreateProjectRequest {
  readonly name: ProjectName;
  readonly template: ProjectTemplate;
  readonly sourceDir?: RelativePath;
}
export function isCreateProjectRequest(value: unknown): value is CreateProjectRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["name","template","sourceDir"].includes(key))) return false;
  if (!(isProjectName(value.name))) return false;
  if (!(isProjectTemplate(value.template))) return false;
  if (value.sourceDir !== undefined && !(isRelativePath(value.sourceDir))) return false;
  return true;
}

export interface CreateProjectResult {
  readonly project: ProjectIdentity;
  readonly manifestPath: RelativePath;
}
export function isCreateProjectResult(value: unknown): value is CreateProjectResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["project","manifestPath"].includes(key))) return false;
  if (!(isProjectIdentity(value.project))) return false;
  if (!(isRelativePath(value.manifestPath))) return false;
  return true;
}

export interface OpenProjectRequest {
  readonly manifestPath: RelativePath;
}
export function isOpenProjectRequest(value: unknown): value is OpenProjectRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["manifestPath"].includes(key))) return false;
  if (!(isRelativePath(value.manifestPath))) return false;
  return true;
}

export interface WorkspaceAccess {
  readonly trusted: boolean;
  readonly writeExpiresAt: number;
}
export function isWorkspaceAccess(value: unknown): value is WorkspaceAccess {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["trusted","writeExpiresAt"].includes(key))) return false;
  if (!(typeof value.trusted === "boolean")) return false;
  if (!(isIntegerIn(value.writeExpiresAt, 0, 4294967295))) return false;
  return true;
}

export interface AccessGrantRequest {
  readonly hours: number;
}
export function isAccessGrantRequest(value: unknown): value is AccessGrantRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["hours"].includes(key))) return false;
  if (!(isIntegerIn(value.hours, 1, 8))) return false;
  return true;
}

export interface OpenProjectResult {
  readonly project: ProjectIdentity;
  readonly sourceDir: RelativePath;
}
export function isOpenProjectResult(value: unknown): value is OpenProjectResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["project","sourceDir"].includes(key))) return false;
  if (!(isProjectIdentity(value.project))) return false;
  if (!(isRelativePath(value.sourceDir))) return false;
  return true;
}

export const WORKBENCH_TYPES = [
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
] as const;

export type WorkbenchType = (typeof WORKBENCH_TYPES)[number];

export function isKnownWorkbenchType(type: string): type is WorkbenchType {
  return (WORKBENCH_TYPES as readonly string[]).includes(type);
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

export function checkWorkbenchValue(type: WorkbenchType, value: unknown): boolean {
  switch (type) {
    case "RelativePath": return isRelativePath(value);
    case "DocumentKey": return isDocumentKey(value);
    case "ProjectId": return isProjectId(value);
    case "ProjectName": return isProjectName(value);
    case "SchemaVersion": return isSchemaVersion(value);
    case "Revision": return isRevision(value);
    case "UtcTimestamp": return isUtcTimestamp(value);
    case "EncodingKind": return isEncodingKind(value);
    case "LineEndingKind": return isLineEndingKind(value);
    case "ConflictKind": return isConflictKind(value);
    case "ProjectTemplate": return isProjectTemplate(value);
    case "ProjectIdentity": return isProjectIdentity(value);
    case "DocumentIdentity": return isDocumentIdentity(value);
    case "FileMetadata": return isFileMetadata(value);
    case "EncodingMetadata": return isEncodingMetadata(value);
    case "ConflictResult": return isConflictResult(value);
    case "RecoveryMetadata": return isRecoveryMetadata(value);
    case "EditorPosition": return isEditorPosition(value);
    case "EditorGroup": return isEditorGroup(value);
    case "EditorViewState": return isEditorViewState(value);
    case "SearchRequest": return isSearchRequest(value);
    case "SearchMatch": return isSearchMatch(value);
    case "SearchResult": return isSearchResult(value);
    case "LayoutState": return isLayoutState(value);
    case "CreateProjectRequest": return isCreateProjectRequest(value);
    case "CreateProjectResult": return isCreateProjectResult(value);
    case "OpenProjectRequest": return isOpenProjectRequest(value);
    case "OpenProjectResult": return isOpenProjectResult(value);
    case "WorkspaceAccess": return isWorkspaceAccess(value);
    case "AccessGrantRequest": return isAccessGrantRequest(value);
    default: return false;
  }
}
