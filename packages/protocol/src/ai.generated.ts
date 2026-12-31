// Generated from contracts/ai.schema.json; run pnpm generate:ai.

export const AI_PROTOCOL = { major: 1, minor: 0 } as const;

export type AiIdentifier = string;
export function isAiIdentifier(value: unknown): value is AiIdentifier {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 64;
}

export type AiMode = "ask" | "plan" | "edit" | "agent" | "debug" | "review";
export function isAiMode(value: unknown): value is AiMode {
  return value === "ask" || value === "plan" || value === "edit" || value === "agent" || value === "debug" || value === "review";
}

export type ProviderKind = "mock" | "localEndpoint" | "cloud";
export function isProviderKind(value: unknown): value is ProviderKind {
  return value === "mock" || value === "localEndpoint" || value === "cloud";
}

export type AiEgressState = "disabled" | "localEndpointOnly" | "cloudEnabled";
export function isAiEgressState(value: unknown): value is AiEgressState {
  return value === "disabled" || value === "localEndpointOnly" || value === "cloudEnabled";
}

export type AiSessionState = "idle" | "awaitingContextConsent" | "streaming" | "awaitingToolApproval" | "awaitingDiffApproval" | "closed" | "error";
export function isAiSessionState(value: unknown): value is AiSessionState {
  return value === "idle" || value === "awaitingContextConsent" || value === "streaming" || value === "awaitingToolApproval" || value === "awaitingDiffApproval" || value === "closed" || value === "error";
}

export interface AiSessionStartRequest {
  readonly schemaVersion: number;
  readonly sessionId: AiIdentifier;
  readonly mode: AiMode;
  readonly providerKind: ProviderKind;
  readonly projectId: string;
}
export function isAiSessionStartRequest(value: unknown): value is AiSessionStartRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["schemaVersion","sessionId","mode","providerKind","projectId"].includes(key))) return false;
  if (!(isIntegerIn(value.schemaVersion, 1, 1))) return false;
  if (!(isAiIdentifier(value.sessionId))) return false;
  if (!(isAiMode(value.mode))) return false;
  if (!(isProviderKind(value.providerKind))) return false;
  if (!(isStringLength(value.projectId, 0, 64))) return false;
  return true;
}

export interface AiSessionStatus {
  readonly sessionId: AiIdentifier;
  readonly mode: AiMode;
  readonly providerKind: ProviderKind;
  readonly egressState: AiEgressState;
  readonly state: AiSessionState;
  readonly message: string;
}
export function isAiSessionStatus(value: unknown): value is AiSessionStatus {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["sessionId","mode","providerKind","egressState","state","message"].includes(key))) return false;
  if (!(isAiIdentifier(value.sessionId))) return false;
  if (!(isAiMode(value.mode))) return false;
  if (!(isProviderKind(value.providerKind))) return false;
  if (!(isAiEgressState(value.egressState))) return false;
  if (!(isAiSessionState(value.state))) return false;
  if (!(isStringLength(value.message, 0, 256))) return false;
  return true;
}

export type ContextProvenance = "projectFile" | "diagnostics" | "gitDiff" | "apiMetadata" | "editorSelection";
export function isContextProvenance(value: unknown): value is ContextProvenance {
  return value === "projectFile" || value === "diagnostics" || value === "gitDiff" || value === "apiMetadata" || value === "editorSelection";
}

export interface ContextItem {
  readonly sourcePath: string;
  readonly provenance: ContextProvenance;
  readonly redacted: boolean;
  readonly byteCount: number;
}
export function isContextItem(value: unknown): value is ContextItem {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["sourcePath","provenance","redacted","byteCount"].includes(key))) return false;
  if (!(isStringLength(value.sourcePath, 0, 260))) return false;
  if (!(isContextProvenance(value.provenance))) return false;
  if (!(typeof value.redacted === "boolean")) return false;
  if (!(isIntegerIn(value.byteCount, 0, 1048576))) return false;
  return true;
}

export interface ContextPack {
  readonly contextPackId: AiIdentifier;
  readonly sessionId: AiIdentifier;
  readonly items: readonly ContextItem[];
  readonly totalBytes: number;
  readonly requiresConsent: boolean;
  readonly truncated: boolean;
}
export function isContextPack(value: unknown): value is ContextPack {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["contextPackId","sessionId","items","totalBytes","requiresConsent","truncated"].includes(key))) return false;
  if (!(isAiIdentifier(value.contextPackId))) return false;
  if (!(isAiIdentifier(value.sessionId))) return false;
  if (!(Array.isArray(value.items) && value.items.every(isContextItem))) return false;
  if (!(isIntegerIn(value.totalBytes, 0, 16777216))) return false;
  if (!(typeof value.requiresConsent === "boolean")) return false;
  if (!(typeof value.truncated === "boolean")) return false;
  return true;
}

export type ConsentDecision = "approved" | "rejected";
export function isConsentDecision(value: unknown): value is ConsentDecision {
  return value === "approved" || value === "rejected";
}

export type AiToolName = "readSearch" | "apiLookup" | "inspectSelection" | "proposePatch" | "validateBuild" | "runMacro" | "terminal";
export function isAiToolName(value: unknown): value is AiToolName {
  return value === "readSearch" || value === "apiLookup" || value === "inspectSelection" || value === "proposePatch" || value === "validateBuild" || value === "runMacro" || value === "terminal";
}

export type AiToolCallStatus = "pendingApproval" | "approved" | "denied" | "executing" | "completed" | "failed" | "refusedUnsupported";
export function isAiToolCallStatus(value: unknown): value is AiToolCallStatus {
  return value === "pendingApproval" || value === "approved" || value === "denied" || value === "executing" || value === "completed" || value === "failed" || value === "refusedUnsupported";
}

export interface AiToolCall {
  readonly toolCallId: AiIdentifier;
  readonly sessionId: AiIdentifier;
  readonly name: AiToolName;
  readonly status: AiToolCallStatus;
  readonly detail: string;
}
export function isAiToolCall(value: unknown): value is AiToolCall {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["toolCallId","sessionId","name","status","detail"].includes(key))) return false;
  if (!(isAiIdentifier(value.toolCallId))) return false;
  if (!(isAiIdentifier(value.sessionId))) return false;
  if (!(isAiToolName(value.name))) return false;
  if (!(isAiToolCallStatus(value.status))) return false;
  if (!(isStringLength(value.detail, 0, 256))) return false;
  return true;
}

export type AiStreamEventKind = "textDelta" | "toolCall" | "structuredOutput" | "usage" | "done" | "error";
export function isAiStreamEventKind(value: unknown): value is AiStreamEventKind {
  return value === "textDelta" || value === "toolCall" || value === "structuredOutput" || value === "usage" || value === "done" || value === "error";
}

export interface AiStreamEvent {
  readonly sequence: number;
  readonly sessionId: AiIdentifier;
  readonly kind: AiStreamEventKind;
  readonly textDelta: string;
  readonly toolCallId: string;
  readonly detail: string;
}
export function isAiStreamEvent(value: unknown): value is AiStreamEvent {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["sequence","sessionId","kind","textDelta","toolCallId","detail"].includes(key))) return false;
  if (!(isIntegerIn(value.sequence, 1, 100000))) return false;
  if (!(isAiIdentifier(value.sessionId))) return false;
  if (!(isAiStreamEventKind(value.kind))) return false;
  if (!(isStringLength(value.textDelta, 0, 1024))) return false;
  if (!(isStringLength(value.toolCallId, 0, 64))) return false;
  if (!(isStringLength(value.detail, 0, 256))) return false;
  return true;
}

export type RevisionToken = string;
export function isRevisionToken(value: unknown): value is RevisionToken {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  if (length < 71 || length > 71) return false;
  if (!value.startsWith("mvxrev-")) return false;
  return [...value.slice("mvxrev-".length)].every((character) => "0123456789abcdef".includes(character));
}

export type AiDiffProposalStatus = "proposed" | "underReview" | "approved" | "rejected" | "applied" | "expired" | "conflict";
export function isAiDiffProposalStatus(value: unknown): value is AiDiffProposalStatus {
  return value === "proposed" || value === "underReview" || value === "approved" || value === "rejected" || value === "applied" || value === "expired" || value === "conflict";
}

export interface AiDiffHunk {
  readonly startLine: number;
  readonly lineCount: number;
  readonly replacement: string;
}
export function isAiDiffHunk(value: unknown): value is AiDiffHunk {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["startLine","lineCount","replacement"].includes(key))) return false;
  if (!(isIntegerIn(value.startLine, 1, 1000000))) return false;
  if (!(isIntegerIn(value.lineCount, 0, 10000))) return false;
  if (!(isStringLength(value.replacement, 0, 8192))) return false;
  return true;
}

export interface AiDiffProposal {
  readonly proposalId: AiIdentifier;
  readonly sessionId: AiIdentifier;
  readonly targetPath: string;
  readonly baseRevisionToken: RevisionToken;
  readonly hunks: readonly AiDiffHunk[];
  readonly summary: string;
  readonly status: AiDiffProposalStatus;
}
export function isAiDiffProposal(value: unknown): value is AiDiffProposal {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["proposalId","sessionId","targetPath","baseRevisionToken","hunks","summary","status"].includes(key))) return false;
  if (!(isAiIdentifier(value.proposalId))) return false;
  if (!(isAiIdentifier(value.sessionId))) return false;
  if (!(isStringLength(value.targetPath, 1, 260))) return false;
  if (!(isRevisionToken(value.baseRevisionToken))) return false;
  if (!(Array.isArray(value.hunks) && value.hunks.every(isAiDiffHunk))) return false;
  if (!(isStringLength(value.summary, 1, 512))) return false;
  if (!(isAiDiffProposalStatus(value.status))) return false;
  return true;
}

export const AI_TYPES = [
  "AiIdentifier",
  "AiMode",
  "ProviderKind",
  "AiEgressState",
  "AiSessionState",
  "AiSessionStartRequest",
  "AiSessionStatus",
  "ContextProvenance",
  "ContextItem",
  "ContextPack",
  "ConsentDecision",
  "AiToolName",
  "AiToolCallStatus",
  "AiToolCall",
  "AiStreamEventKind",
  "AiStreamEvent",
  "RevisionToken",
  "AiDiffProposalStatus",
  "AiDiffHunk",
  "AiDiffProposal",
] as const;

export type AiType = (typeof AI_TYPES)[number];

export function isKnownAiType(type: string): type is AiType {
  return (AI_TYPES as readonly string[]).includes(type);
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

export function checkAiValue(type: AiType, value: unknown): boolean {
  switch (type) {
    case "AiIdentifier": return isAiIdentifier(value);
    case "AiMode": return isAiMode(value);
    case "ProviderKind": return isProviderKind(value);
    case "AiEgressState": return isAiEgressState(value);
    case "AiSessionState": return isAiSessionState(value);
    case "AiSessionStartRequest": return isAiSessionStartRequest(value);
    case "AiSessionStatus": return isAiSessionStatus(value);
    case "ContextProvenance": return isContextProvenance(value);
    case "ContextItem": return isContextItem(value);
    case "ContextPack": return isContextPack(value);
    case "ConsentDecision": return isConsentDecision(value);
    case "AiToolName": return isAiToolName(value);
    case "AiToolCallStatus": return isAiToolCallStatus(value);
    case "AiToolCall": return isAiToolCall(value);
    case "AiStreamEventKind": return isAiStreamEventKind(value);
    case "AiStreamEvent": return isAiStreamEvent(value);
    case "RevisionToken": return isRevisionToken(value);
    case "AiDiffProposalStatus": return isAiDiffProposalStatus(value);
    case "AiDiffHunk": return isAiDiffHunk(value);
    case "AiDiffProposal": return isAiDiffProposal(value);
    default: return false;
  }
}
