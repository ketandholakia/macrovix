// Generated from contracts/runtime.schema.json; run pnpm generate:execution.

export const EXECUTION_PROTOCOL = { major: 1, minor: 0 } as const;

export type Identifier = string;
export function isIdentifier(value: unknown): value is Identifier {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 64;
}

export type RelativePath = string;
export function isRelativePath(value: unknown): value is RelativePath {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 260;
}

export type EntryPoint = string;
export function isEntryPoint(value: unknown): value is EntryPoint {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 256;
}

export interface LogLine {
  readonly sequence: number;
  readonly text: string;
}
export function isLogLine(value: unknown): value is LogLine {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["sequence","text"].includes(key))) return false;
  if (!(isIntegerIn(value.sequence, 1, 100000))) return false;
  if (!(isStringLength(value.text, 0, 1024))) return false;
  return true;
}

export type TimeoutMs = number;
export function isTimeoutMs(value: unknown): value is TimeoutMs {
  return typeof value === "number" && Number.isInteger(value) && value >= 1 && value <= 300000;
}

export type RuntimeKind = "mock" | "vba" | "dotnet" | "python" | "javascript";
export function isRuntimeKind(value: unknown): value is RuntimeKind {
  return value === "mock" || value === "vba" || value === "dotnet" || value === "python" || value === "javascript";
}

export type RuntimeCapabilityState = "verified" | "simulated" | "unsupported" | "unknown";
export function isRuntimeCapabilityState(value: unknown): value is RuntimeCapabilityState {
  return value === "verified" || value === "simulated" || value === "unsupported" || value === "unknown";
}

export type ExecutionLifecycleState = "queued" | "validating" | "awaitingApproval" | "running" | "completed" | "failed" | "cancelled" | "unknown";
export function isExecutionLifecycleState(value: unknown): value is ExecutionLifecycleState {
  return value === "queued" || value === "validating" || value === "awaitingApproval" || value === "running" || value === "completed" || value === "failed" || value === "cancelled" || value === "unknown";
}

export type RpcDispatchOutcome = "NOT_DISPATCHED" | "SUCCEEDED" | "FAILED" | "UNKNOWN";
export function isRpcDispatchOutcome(value: unknown): value is RpcDispatchOutcome {
  return value === "NOT_DISPATCHED" || value === "SUCCEEDED" || value === "FAILED" || value === "UNKNOWN";
}

export type DiagnosticLevel = "info" | "warning" | "error";
export function isDiagnosticLevel(value: unknown): value is DiagnosticLevel {
  return value === "info" || value === "warning" || value === "error";
}

export interface RuntimeDescriptor {
  readonly id: Identifier;
  readonly kind: RuntimeKind;
  readonly displayName: string;
  readonly provenance: string;
  readonly capabilityState: RuntimeCapabilityState;
  readonly supportsDebug: boolean;
  readonly supportsBatch: boolean;
}
export function isRuntimeDescriptor(value: unknown): value is RuntimeDescriptor {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["id","kind","displayName","provenance","capabilityState","supportsDebug","supportsBatch"].includes(key))) return false;
  if (!(isIdentifier(value.id))) return false;
  if (!(isRuntimeKind(value.kind))) return false;
  if (!(isStringLength(value.displayName, 1, 128))) return false;
  if (!(isStringLength(value.provenance, 1, 64))) return false;
  if (!(isRuntimeCapabilityState(value.capabilityState))) return false;
  if (!(typeof value.supportsDebug === "boolean")) return false;
  if (!(typeof value.supportsBatch === "boolean")) return false;
  return true;
}

export interface ExecutionRequest {
  readonly schemaVersion: number;
  readonly executionId: Identifier;
  readonly projectId: Identifier;
  readonly sessionId: Identifier;
  readonly runtime: RuntimeKind;
  readonly entryPoint: EntryPoint;
  readonly timeoutMs: TimeoutMs;
  readonly permissionProfileId: Identifier;
  readonly argumentsSummary: string;
}
export function isExecutionRequest(value: unknown): value is ExecutionRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["schemaVersion","executionId","projectId","sessionId","runtime","entryPoint","timeoutMs","permissionProfileId","argumentsSummary"].includes(key))) return false;
  if (!(isIntegerIn(value.schemaVersion, 1, 1))) return false;
  if (!(isIdentifier(value.executionId))) return false;
  if (!(isIdentifier(value.projectId))) return false;
  if (!(isIdentifier(value.sessionId))) return false;
  if (!(isRuntimeKind(value.runtime))) return false;
  if (!(isEntryPoint(value.entryPoint))) return false;
  if (!(isTimeoutMs(value.timeoutMs))) return false;
  if (!(isIdentifier(value.permissionProfileId))) return false;
  if (!(isStringLength(value.argumentsSummary, 0, 1024))) return false;
  return true;
}

export interface ExecutionDiagnosticEvent {
  readonly sequence: number;
  readonly level: DiagnosticLevel;
  readonly category: Identifier;
  readonly message: string;
  readonly sourcePath: string;
  readonly line: number;
}
export function isExecutionDiagnosticEvent(value: unknown): value is ExecutionDiagnosticEvent {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["sequence","level","category","message","sourcePath","line"].includes(key))) return false;
  if (!(isIntegerIn(value.sequence, 1, 100000))) return false;
  if (!(isDiagnosticLevel(value.level))) return false;
  if (!(isIdentifier(value.category))) return false;
  if (!(isStringLength(value.message, 1, 512))) return false;
  if (!(isStringLength(value.sourcePath, 0, 260))) return false;
  if (!(isIntegerIn(value.line, 0, 1000000))) return false;
  return true;
}

export interface ExecutionResult {
  readonly executionId: Identifier;
  readonly sessionId: Identifier;
  readonly runtime: RuntimeKind;
  readonly lifecycle: ExecutionLifecycleState;
  readonly rpcOutcome: RpcDispatchOutcome;
  readonly provenance: string;
  readonly logLineCount: number;
  readonly logTruncated: boolean;
  readonly logs: readonly LogLine[];
  readonly diagnostics: readonly ExecutionDiagnosticEvent[];
  readonly recoveryRequired: boolean;
  readonly errorCode: string;
  readonly errorMessage: string;
}
export function isExecutionResult(value: unknown): value is ExecutionResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["executionId","sessionId","runtime","lifecycle","rpcOutcome","provenance","logLineCount","logTruncated","logs","diagnostics","recoveryRequired","errorCode","errorMessage"].includes(key))) return false;
  if (!(isIdentifier(value.executionId))) return false;
  if (!(isIdentifier(value.sessionId))) return false;
  if (!(isRuntimeKind(value.runtime))) return false;
  if (!(isExecutionLifecycleState(value.lifecycle))) return false;
  if (!(isRpcDispatchOutcome(value.rpcOutcome))) return false;
  if (!(isStringLength(value.provenance, 1, 64))) return false;
  if (!(isIntegerIn(value.logLineCount, 0, 2000))) return false;
  if (!(typeof value.logTruncated === "boolean")) return false;
  if (!(Array.isArray(value.logs) && value.logs.every(isLogLine))) return false;
  if (!(Array.isArray(value.diagnostics) && value.diagnostics.every(isExecutionDiagnosticEvent))) return false;
  if (!(typeof value.recoveryRequired === "boolean")) return false;
  if (!(isStringLength(value.errorCode, 0, 64))) return false;
  if (!(isStringLength(value.errorMessage, 0, 512))) return false;
  return true;
}

export interface ExecutionCancelRequest {
  readonly executionId: Identifier;
  readonly sessionId: Identifier;
}
export function isExecutionCancelRequest(value: unknown): value is ExecutionCancelRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["executionId","sessionId"].includes(key))) return false;
  if (!(isIdentifier(value.executionId))) return false;
  if (!(isIdentifier(value.sessionId))) return false;
  return true;
}

export interface ExecutionCancelResult {
  readonly executionId: Identifier;
  readonly lifecycle: ExecutionLifecycleState;
  readonly rpcOutcome: RpcDispatchOutcome;
  readonly accepted: boolean;
  readonly detail: string;
}
export function isExecutionCancelResult(value: unknown): value is ExecutionCancelResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["executionId","lifecycle","rpcOutcome","accepted","detail"].includes(key))) return false;
  if (!(isIdentifier(value.executionId))) return false;
  if (!(isExecutionLifecycleState(value.lifecycle))) return false;
  if (!(isRpcDispatchOutcome(value.rpcOutcome))) return false;
  if (!(typeof value.accepted === "boolean")) return false;
  if (!(isStringLength(value.detail, 1, 256))) return false;
  return true;
}

export type DebugSessionState = "starting" | "running" | "paused" | "terminated" | "unsupported";
export function isDebugSessionState(value: unknown): value is DebugSessionState {
  return value === "starting" || value === "running" || value === "paused" || value === "terminated" || value === "unsupported";
}

export type DebugStepKind = "continue" | "pause" | "stepOver" | "stepInto" | "stepOut" | "terminate";
export function isDebugStepKind(value: unknown): value is DebugStepKind {
  return value === "continue" || value === "pause" || value === "stepOver" || value === "stepInto" || value === "stepOut" || value === "terminate";
}

export interface BreakpointSpec {
  readonly id: Identifier;
  readonly sourcePath: RelativePath;
  readonly line: number;
  readonly verified: boolean;
}
export function isBreakpointSpec(value: unknown): value is BreakpointSpec {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["id","sourcePath","line","verified"].includes(key))) return false;
  if (!(isIdentifier(value.id))) return false;
  if (!(isRelativePath(value.sourcePath))) return false;
  if (!(isIntegerIn(value.line, 1, 1000000))) return false;
  if (!(typeof value.verified === "boolean")) return false;
  return true;
}

export interface StackFrame {
  readonly id: number;
  readonly name: string;
  readonly sourcePath: RelativePath;
  readonly line: number;
}
export function isStackFrame(value: unknown): value is StackFrame {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["id","name","sourcePath","line"].includes(key))) return false;
  if (!(isIntegerIn(value.id, 1, 1000))) return false;
  if (!(isStringLength(value.name, 1, 128))) return false;
  if (!(isRelativePath(value.sourcePath))) return false;
  if (!(isIntegerIn(value.line, 1, 1000000))) return false;
  return true;
}

export interface VariableEntry {
  readonly name: Identifier;
  readonly typeName: Identifier;
  readonly valuePreview: string;
}
export function isVariableEntry(value: unknown): value is VariableEntry {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["name","typeName","valuePreview"].includes(key))) return false;
  if (!(isIdentifier(value.name))) return false;
  if (!(isIdentifier(value.typeName))) return false;
  if (!(isStringLength(value.valuePreview, 0, 256))) return false;
  return true;
}

export interface DebugSessionStartRequest {
  readonly sessionId: Identifier;
  readonly projectId: Identifier;
  readonly runtime: RuntimeKind;
  readonly entryPoint: EntryPoint;
  readonly breakpoints: readonly BreakpointSpec[];
}
export function isDebugSessionStartRequest(value: unknown): value is DebugSessionStartRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["sessionId","projectId","runtime","entryPoint","breakpoints"].includes(key))) return false;
  if (!(isIdentifier(value.sessionId))) return false;
  if (!(isIdentifier(value.projectId))) return false;
  if (!(isRuntimeKind(value.runtime))) return false;
  if (!(isEntryPoint(value.entryPoint))) return false;
  if (!(Array.isArray(value.breakpoints) && value.breakpoints.every(isBreakpointSpec))) return false;
  return true;
}

export interface DebugStepRequest {
  readonly sessionId: Identifier;
  readonly action: DebugStepKind;
  readonly frameId: number;
}
export function isDebugStepRequest(value: unknown): value is DebugStepRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["sessionId","action","frameId"].includes(key))) return false;
  if (!(isIdentifier(value.sessionId))) return false;
  if (!(isDebugStepKind(value.action))) return false;
  if (!(isIntegerIn(value.frameId, 0, 1000))) return false;
  return true;
}

export interface DebugSessionStatus {
  readonly sessionId: Identifier;
  readonly runtime: RuntimeKind;
  readonly provenance: string;
  readonly state: DebugSessionState;
  readonly frames: readonly StackFrame[];
  readonly variables: readonly VariableEntry[];
  readonly message: string;
}
export function isDebugSessionStatus(value: unknown): value is DebugSessionStatus {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["sessionId","runtime","provenance","state","frames","variables","message"].includes(key))) return false;
  if (!(isIdentifier(value.sessionId))) return false;
  if (!(isRuntimeKind(value.runtime))) return false;
  if (!(isStringLength(value.provenance, 1, 64))) return false;
  if (!(isDebugSessionState(value.state))) return false;
  if (!(Array.isArray(value.frames) && value.frames.every(isStackFrame))) return false;
  if (!(Array.isArray(value.variables) && value.variables.every(isVariableEntry))) return false;
  if (!(isStringLength(value.message, 0, 256))) return false;
  return true;
}

export type BatchCollisionPolicy = "fail" | "skip" | "overwriteWithApproval";
export function isBatchCollisionPolicy(value: unknown): value is BatchCollisionPolicy {
  return value === "fail" || value === "skip" || value === "overwriteWithApproval";
}

export type BatchItemOutcome = "completed" | "failed" | "skipped" | "collisionRefused" | "cancelled" | "unknown";
export function isBatchItemOutcome(value: unknown): value is BatchItemOutcome {
  return value === "completed" || value === "failed" || value === "skipped" || value === "collisionRefused" || value === "cancelled" || value === "unknown";
}

export interface BatchItemRequest {
  readonly itemId: Identifier;
  readonly sourcePath: RelativePath;
  readonly outputPath: RelativePath;
}
export function isBatchItemRequest(value: unknown): value is BatchItemRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["itemId","sourcePath","outputPath"].includes(key))) return false;
  if (!(isIdentifier(value.itemId))) return false;
  if (!(isRelativePath(value.sourcePath))) return false;
  if (!(isRelativePath(value.outputPath))) return false;
  return true;
}

export interface BatchItemResult {
  readonly itemId: Identifier;
  readonly outcome: BatchItemOutcome;
  readonly detail: string;
}
export function isBatchItemResult(value: unknown): value is BatchItemResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["itemId","outcome","detail"].includes(key))) return false;
  if (!(isIdentifier(value.itemId))) return false;
  if (!(isBatchItemOutcome(value.outcome))) return false;
  if (!(isStringLength(value.detail, 0, 256))) return false;
  return true;
}

export interface BatchRunRequest {
  readonly batchId: Identifier;
  readonly projectId: Identifier;
  readonly runtime: RuntimeKind;
  readonly collisionPolicy: BatchCollisionPolicy;
  readonly items: readonly BatchItemRequest[];
}
export function isBatchRunRequest(value: unknown): value is BatchRunRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["batchId","projectId","runtime","collisionPolicy","items"].includes(key))) return false;
  if (!(isIdentifier(value.batchId))) return false;
  if (!(isIdentifier(value.projectId))) return false;
  if (!(isRuntimeKind(value.runtime))) return false;
  if (!(isBatchCollisionPolicy(value.collisionPolicy))) return false;
  if (!(Array.isArray(value.items) && value.items.every(isBatchItemRequest))) return false;
  return true;
}

export interface BatchRunResult {
  readonly batchId: Identifier;
  readonly provenance: string;
  readonly completedCount: number;
  readonly failedCount: number;
  readonly results: readonly BatchItemResult[];
}
export function isBatchRunResult(value: unknown): value is BatchRunResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["batchId","provenance","completedCount","failedCount","results"].includes(key))) return false;
  if (!(isIdentifier(value.batchId))) return false;
  if (!(isStringLength(value.provenance, 1, 64))) return false;
  if (!(isIntegerIn(value.completedCount, 0, 256))) return false;
  if (!(isIntegerIn(value.failedCount, 0, 256))) return false;
  if (!(Array.isArray(value.results) && value.results.every(isBatchItemResult))) return false;
  return true;
}

export const EXECUTION_TYPES = [
  "Identifier",
  "RelativePath",
  "EntryPoint",
  "LogLine",
  "TimeoutMs",
  "RuntimeKind",
  "RuntimeCapabilityState",
  "ExecutionLifecycleState",
  "RpcDispatchOutcome",
  "DiagnosticLevel",
  "RuntimeDescriptor",
  "ExecutionRequest",
  "ExecutionDiagnosticEvent",
  "ExecutionResult",
  "ExecutionCancelRequest",
  "ExecutionCancelResult",
  "DebugSessionState",
  "DebugStepKind",
  "BreakpointSpec",
  "StackFrame",
  "VariableEntry",
  "DebugSessionStartRequest",
  "DebugStepRequest",
  "DebugSessionStatus",
  "BatchCollisionPolicy",
  "BatchItemOutcome",
  "BatchItemRequest",
  "BatchItemResult",
  "BatchRunRequest",
  "BatchRunResult",
] as const;

export type ExecutionType = (typeof EXECUTION_TYPES)[number];

export function isKnownExecutionType(type: string): type is ExecutionType {
  return (EXECUTION_TYPES as readonly string[]).includes(type);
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

export function checkExecutionValue(type: ExecutionType, value: unknown): boolean {
  switch (type) {
    case "Identifier": return isIdentifier(value);
    case "RelativePath": return isRelativePath(value);
    case "EntryPoint": return isEntryPoint(value);
    case "LogLine": return isLogLine(value);
    case "TimeoutMs": return isTimeoutMs(value);
    case "RuntimeKind": return isRuntimeKind(value);
    case "RuntimeCapabilityState": return isRuntimeCapabilityState(value);
    case "ExecutionLifecycleState": return isExecutionLifecycleState(value);
    case "RpcDispatchOutcome": return isRpcDispatchOutcome(value);
    case "DiagnosticLevel": return isDiagnosticLevel(value);
    case "RuntimeDescriptor": return isRuntimeDescriptor(value);
    case "ExecutionRequest": return isExecutionRequest(value);
    case "ExecutionDiagnosticEvent": return isExecutionDiagnosticEvent(value);
    case "ExecutionResult": return isExecutionResult(value);
    case "ExecutionCancelRequest": return isExecutionCancelRequest(value);
    case "ExecutionCancelResult": return isExecutionCancelResult(value);
    case "DebugSessionState": return isDebugSessionState(value);
    case "DebugStepKind": return isDebugStepKind(value);
    case "BreakpointSpec": return isBreakpointSpec(value);
    case "StackFrame": return isStackFrame(value);
    case "VariableEntry": return isVariableEntry(value);
    case "DebugSessionStartRequest": return isDebugSessionStartRequest(value);
    case "DebugStepRequest": return isDebugStepRequest(value);
    case "DebugSessionStatus": return isDebugSessionStatus(value);
    case "BatchCollisionPolicy": return isBatchCollisionPolicy(value);
    case "BatchItemOutcome": return isBatchItemOutcome(value);
    case "BatchItemRequest": return isBatchItemRequest(value);
    case "BatchItemResult": return isBatchItemResult(value);
    case "BatchRunRequest": return isBatchRunRequest(value);
    case "BatchRunResult": return isBatchRunResult(value);
    default: return false;
  }
}
