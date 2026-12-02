// Generated from contracts/visual.schema.json; run pnpm generate:visual.

export const VISUAL_PROTOCOL = { major: 1, minor: 0 } as const;

export type ProjectId = string;
export function isProjectId(value: unknown): value is ProjectId {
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

export type Identifier = string;
export function isIdentifier(value: unknown): value is Identifier {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 64;
}

export type DisplayLabel = string;
export function isDisplayLabel(value: unknown): value is DisplayLabel {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 128;
}

export type EventHandlerRef = string;
export function isEventHandlerRef(value: unknown): value is EventHandlerRef {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 256;
}

export type VisualSeverity = "error" | "warning" | "info";
export function isVisualSeverity(value: unknown): value is VisualSeverity {
  return value === "error" || value === "warning" || value === "info";
}

export type ControlKind = "label" | "textInput" | "multilineInput" | "button" | "checkbox" | "radioButton" | "comboBox" | "listBox" | "numericInput" | "groupBox" | "panel" | "slider" | "progressIndicator" | "tabs" | "image";
export function isControlKind(value: unknown): value is ControlKind {
  return value === "label" || value === "textInput" || value === "multilineInput" || value === "button" || value === "checkbox" || value === "radioButton" || value === "comboBox" || value === "listBox" || value === "numericInput" || value === "groupBox" || value === "panel" || value === "slider" || value === "progressIndicator" || value === "tabs" || value === "image";
}

export type WorkflowNodeKind = "trigger" | "document" | "selection" | "shape" | "export" | "condition" | "loop" | "subworkflow" | "script";
export function isWorkflowNodeKind(value: unknown): value is WorkflowNodeKind {
  return value === "trigger" || value === "document" || value === "selection" || value === "shape" || value === "export" || value === "condition" || value === "loop" || value === "subworkflow" || value === "script";
}

export type WorkflowPortType = "flow" | "documentRef" | "selectionRef" | "shapeRef" | "boolean" | "number" | "string" | "any";
export function isWorkflowPortType(value: unknown): value is WorkflowPortType {
  return value === "flow" || value === "documentRef" || value === "selectionRef" || value === "shapeRef" || value === "boolean" || value === "number" || value === "string" || value === "any";
}

export type WorkflowVariableType = "string" | "number" | "boolean" | "documentRef" | "selectionRef" | "shapeRef";
export function isWorkflowVariableType(value: unknown): value is WorkflowVariableType {
  return value === "string" || value === "number" || value === "boolean" || value === "documentRef" || value === "selectionRef" || value === "shapeRef";
}

export interface ValidationDiagnostic {
  readonly code: Identifier;
  readonly severity: VisualSeverity;
  readonly targetId: string;
  readonly message: string;
}
export function isValidationDiagnostic(value: unknown): value is ValidationDiagnostic {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["code","severity","targetId","message"].includes(key))) return false;
  if (!(isIdentifier(value.code))) return false;
  if (!(isVisualSeverity(value.severity))) return false;
  if (!(isStringLength(value.targetId, 0, 64))) return false;
  if (!(isStringLength(value.message, 1, 512))) return false;
  return true;
}

export interface FormValidateRequest {
  readonly projectId: ProjectId;
  readonly relativePath: RelativePath;
  readonly content: string;
}
export function isFormValidateRequest(value: unknown): value is FormValidateRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["projectId","relativePath","content"].includes(key))) return false;
  if (!(isProjectId(value.projectId))) return false;
  if (!(isRelativePath(value.relativePath))) return false;
  if (!(isStringLength(value.content, 1, 1048576))) return false;
  return true;
}

export interface FormValidateResult {
  readonly valid: boolean;
  readonly schemaVersion: number;
  readonly controlCount: number;
  readonly maxDepth: number;
  readonly diagnostics: readonly ValidationDiagnostic[];
}
export function isFormValidateResult(value: unknown): value is FormValidateResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["valid","schemaVersion","controlCount","maxDepth","diagnostics"].includes(key))) return false;
  if (!(typeof value.valid === "boolean")) return false;
  if (!(isIntegerIn(value.schemaVersion, 0, 65535))) return false;
  if (!(isIntegerIn(value.controlCount, 0, 256))) return false;
  if (!(isIntegerIn(value.maxDepth, 0, 64))) return false;
  if (!(Array.isArray(value.diagnostics) && value.diagnostics.every(isValidationDiagnostic))) return false;
  return true;
}

export type EventResolutionStatus = "resolved" | "missing" | "ambiguous" | "unsupported";
export function isEventResolutionStatus(value: unknown): value is EventResolutionStatus {
  return value === "resolved" || value === "missing" || value === "ambiguous" || value === "unsupported";
}

export interface EventBindingResolution {
  readonly controlId: Identifier;
  readonly eventName: Identifier;
  readonly handlerRef: EventHandlerRef;
  readonly status: EventResolutionStatus;
  readonly candidateCount: number;
  readonly detail: string;
}
export function isEventBindingResolution(value: unknown): value is EventBindingResolution {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["controlId","eventName","handlerRef","status","candidateCount","detail"].includes(key))) return false;
  if (!(isIdentifier(value.controlId))) return false;
  if (!(isIdentifier(value.eventName))) return false;
  if (!(isEventHandlerRef(value.handlerRef))) return false;
  if (!(isEventResolutionStatus(value.status))) return false;
  if (!(isIntegerIn(value.candidateCount, 0, 256))) return false;
  if (!(isStringLength(value.detail, 1, 256))) return false;
  return true;
}

export interface FormResolveEventsRequest {
  readonly projectId: ProjectId;
  readonly relativePath: RelativePath;
  readonly content: string;
  readonly indexGeneration: number;
}
export function isFormResolveEventsRequest(value: unknown): value is FormResolveEventsRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["projectId","relativePath","content","indexGeneration"].includes(key))) return false;
  if (!(isProjectId(value.projectId))) return false;
  if (!(isRelativePath(value.relativePath))) return false;
  if (!(isStringLength(value.content, 1, 1048576))) return false;
  if (!(isIntegerIn(value.indexGeneration, 0, 4294967295))) return false;
  return true;
}

export interface FormResolveEventsResult {
  readonly indexGeneration: number;
  readonly bindings: readonly EventBindingResolution[];
}
export function isFormResolveEventsResult(value: unknown): value is FormResolveEventsResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["indexGeneration","bindings"].includes(key))) return false;
  if (!(isIntegerIn(value.indexGeneration, 0, 4294967295))) return false;
  if (!(Array.isArray(value.bindings) && value.bindings.every(isEventBindingResolution))) return false;
  return true;
}

export interface WorkflowValidateRequest {
  readonly projectId: ProjectId;
  readonly relativePath: RelativePath;
  readonly content: string;
}
export function isWorkflowValidateRequest(value: unknown): value is WorkflowValidateRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["projectId","relativePath","content"].includes(key))) return false;
  if (!(isProjectId(value.projectId))) return false;
  if (!(isRelativePath(value.relativePath))) return false;
  if (!(isStringLength(value.content, 1, 1048576))) return false;
  return true;
}

export interface WorkflowValidateResult {
  readonly valid: boolean;
  readonly schemaVersion: number;
  readonly nodeCount: number;
  readonly edgeCount: number;
  readonly diagnostics: readonly ValidationDiagnostic[];
}
export function isWorkflowValidateResult(value: unknown): value is WorkflowValidateResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["valid","schemaVersion","nodeCount","edgeCount","diagnostics"].includes(key))) return false;
  if (!(typeof value.valid === "boolean")) return false;
  if (!(isIntegerIn(value.schemaVersion, 0, 65535))) return false;
  if (!(isIntegerIn(value.nodeCount, 0, 256))) return false;
  if (!(isIntegerIn(value.edgeCount, 0, 512))) return false;
  if (!(Array.isArray(value.diagnostics) && value.diagnostics.every(isValidationDiagnostic))) return false;
  return true;
}

export type SimulationStatus = "completed" | "failed" | "cancelled" | "stepLimitReached" | "unsupported";
export function isSimulationStatus(value: unknown): value is SimulationStatus {
  return value === "completed" || value === "failed" || value === "cancelled" || value === "stepLimitReached" || value === "unsupported";
}

export type SimulationMode = "mock-simulation";
export function isSimulationMode(value: unknown): value is SimulationMode {
  return value === "mock-simulation";
}

export type SimulationNodeOutcome = "ok" | "skipped" | "failed" | "unsupported";
export function isSimulationNodeOutcome(value: unknown): value is SimulationNodeOutcome {
  return value === "ok" || value === "skipped" || value === "failed" || value === "unsupported";
}

export interface SimulationNodeTrace {
  readonly step: number;
  readonly nodeId: Identifier;
  readonly nodeType: WorkflowNodeKind;
  readonly outcome: SimulationNodeOutcome;
  readonly inputSummary: string;
  readonly outputSummary: string;
}
export function isSimulationNodeTrace(value: unknown): value is SimulationNodeTrace {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["step","nodeId","nodeType","outcome","inputSummary","outputSummary"].includes(key))) return false;
  if (!(isIntegerIn(value.step, 1, 10000))) return false;
  if (!(isIdentifier(value.nodeId))) return false;
  if (!(isWorkflowNodeKind(value.nodeType))) return false;
  if (!(isSimulationNodeOutcome(value.outcome))) return false;
  if (!(isStringLength(value.inputSummary, 0, 256))) return false;
  if (!(isStringLength(value.outputSummary, 0, 256))) return false;
  return true;
}

export interface WorkflowSimulateRequest {
  readonly projectId: ProjectId;
  readonly relativePath: RelativePath;
  readonly content: string;
  readonly maxSteps: number;
}
export function isWorkflowSimulateRequest(value: unknown): value is WorkflowSimulateRequest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["projectId","relativePath","content","maxSteps"].includes(key))) return false;
  if (!(isProjectId(value.projectId))) return false;
  if (!(isRelativePath(value.relativePath))) return false;
  if (!(isStringLength(value.content, 1, 1048576))) return false;
  if (!(isIntegerIn(value.maxSteps, 1, 10000))) return false;
  return true;
}

export interface WorkflowSimulateResult {
  readonly mode: SimulationMode;
  readonly status: SimulationStatus;
  readonly stepsExecuted: number;
  readonly truncated: boolean;
  readonly traces: readonly SimulationNodeTrace[];
  readonly diagnostics: readonly ValidationDiagnostic[];
}
export function isWorkflowSimulateResult(value: unknown): value is WorkflowSimulateResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["mode","status","stepsExecuted","truncated","traces","diagnostics"].includes(key))) return false;
  if (!(isSimulationMode(value.mode))) return false;
  if (!(isSimulationStatus(value.status))) return false;
  if (!(isIntegerIn(value.stepsExecuted, 0, 10000))) return false;
  if (!(typeof value.truncated === "boolean")) return false;
  if (!(Array.isArray(value.traces) && value.traces.every(isSimulationNodeTrace))) return false;
  if (!(Array.isArray(value.diagnostics) && value.diagnostics.every(isValidationDiagnostic))) return false;
  return true;
}

export type RecordingProvenance = "mock" | "native";
export function isRecordingProvenance(value: unknown): value is RecordingProvenance {
  return value === "mock" || value === "native";
}

export type RecordedActionStatus = "supported" | "unsupported";
export function isRecordedActionStatus(value: unknown): value is RecordedActionStatus {
  return value === "supported" || value === "unsupported";
}

export interface RecordedAction {
  readonly id: Identifier;
  readonly actionType: Identifier;
  readonly targetKind: Identifier;
  readonly summary: string;
  readonly provenance: RecordingProvenance;
  readonly status: RecordedActionStatus;
}
export function isRecordedAction(value: unknown): value is RecordedAction {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["id","actionType","targetKind","summary","provenance","status"].includes(key))) return false;
  if (!(isIdentifier(value.id))) return false;
  if (!(isIdentifier(value.actionType))) return false;
  if (!(isIdentifier(value.targetKind))) return false;
  if (!(isStringLength(value.summary, 1, 256))) return false;
  if (!(isRecordingProvenance(value.provenance))) return false;
  if (!(isRecordedActionStatus(value.status))) return false;
  return true;
}

export const VISUAL_TYPES = [
  "ProjectId",
  "RelativePath",
  "Identifier",
  "DisplayLabel",
  "EventHandlerRef",
  "VisualSeverity",
  "ControlKind",
  "WorkflowNodeKind",
  "WorkflowPortType",
  "WorkflowVariableType",
  "ValidationDiagnostic",
  "FormValidateRequest",
  "FormValidateResult",
  "EventResolutionStatus",
  "EventBindingResolution",
  "FormResolveEventsRequest",
  "FormResolveEventsResult",
  "WorkflowValidateRequest",
  "WorkflowValidateResult",
  "SimulationStatus",
  "SimulationMode",
  "SimulationNodeOutcome",
  "SimulationNodeTrace",
  "WorkflowSimulateRequest",
  "WorkflowSimulateResult",
  "RecordingProvenance",
  "RecordedActionStatus",
  "RecordedAction",
] as const;

export type VisualType = (typeof VISUAL_TYPES)[number];

export function isKnownVisualType(type: string): type is VisualType {
  return (VISUAL_TYPES as readonly string[]).includes(type);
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

export function checkVisualValue(type: VisualType, value: unknown): boolean {
  switch (type) {
    case "ProjectId": return isProjectId(value);
    case "RelativePath": return isRelativePath(value);
    case "Identifier": return isIdentifier(value);
    case "DisplayLabel": return isDisplayLabel(value);
    case "EventHandlerRef": return isEventHandlerRef(value);
    case "VisualSeverity": return isVisualSeverity(value);
    case "ControlKind": return isControlKind(value);
    case "WorkflowNodeKind": return isWorkflowNodeKind(value);
    case "WorkflowPortType": return isWorkflowPortType(value);
    case "WorkflowVariableType": return isWorkflowVariableType(value);
    case "ValidationDiagnostic": return isValidationDiagnostic(value);
    case "FormValidateRequest": return isFormValidateRequest(value);
    case "FormValidateResult": return isFormValidateResult(value);
    case "EventResolutionStatus": return isEventResolutionStatus(value);
    case "EventBindingResolution": return isEventBindingResolution(value);
    case "FormResolveEventsRequest": return isFormResolveEventsRequest(value);
    case "FormResolveEventsResult": return isFormResolveEventsResult(value);
    case "WorkflowValidateRequest": return isWorkflowValidateRequest(value);
    case "WorkflowValidateResult": return isWorkflowValidateResult(value);
    case "SimulationStatus": return isSimulationStatus(value);
    case "SimulationMode": return isSimulationMode(value);
    case "SimulationNodeOutcome": return isSimulationNodeOutcome(value);
    case "SimulationNodeTrace": return isSimulationNodeTrace(value);
    case "WorkflowSimulateRequest": return isWorkflowSimulateRequest(value);
    case "WorkflowSimulateResult": return isWorkflowSimulateResult(value);
    case "RecordingProvenance": return isRecordingProvenance(value);
    case "RecordedActionStatus": return isRecordedActionStatus(value);
    case "RecordedAction": return isRecordedAction(value);
    default: return false;
  }
}
