// Generated from contracts/bridge-methods.schema.json; run pnpm generate:bridge.

export const BRIDGE_PROTOCOL = { major: 1, minor: 0 } as const;

export interface EmptyParams {
}
export function isEmptyParams(value: unknown): value is EmptyParams {
  if (!isRecord(value)) return false;
  return Object.keys(value).length === 0;
}

export interface EmptyResult {
}
export function isEmptyResult(value: unknown): value is EmptyResult {
  if (!isRecord(value)) return false;
  return Object.keys(value).length === 0;
}

export type BridgeMode = "offline" | "mock" | "native";
export function isBridgeMode(value: unknown): value is BridgeMode {
  return value === "offline" || value === "mock" || value === "native";
}

export type ConnectionState = "disconnected" | "connected";
export function isConnectionState(value: unknown): value is ConnectionState {
  return value === "disconnected" || value === "connected";
}

export type Apartment = "STA" | "MTA";
export function isApartment(value: unknown): value is Apartment {
  return value === "STA" || value === "MTA";
}

export type CapabilityStatus = "verified" | "unsupported" | "unknown";
export function isCapabilityStatus(value: unknown): value is CapabilityStatus {
  return value === "verified" || value === "unsupported" || value === "unknown";
}

export interface HealthResult {
  readonly mode: BridgeMode;
  readonly state: ConnectionState;
  readonly activationAvailable: boolean;
  readonly apartment?: Apartment;
  readonly threadId?: number;
}
export function isHealthResult(value: unknown): value is HealthResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["mode","state","activationAvailable","apartment","threadId"].includes(key))) return false;
  if (!(isBridgeMode(value.mode))) return false;
  if (!(isConnectionState(value.state))) return false;
  if (!(typeof value.activationAvailable === "boolean")) return false;
  if (value.apartment !== undefined && !(isApartment(value.apartment))) return false;
  if (value.threadId !== undefined && !(isIntegerIn(value.threadId, 1, 4294967295))) return false;
  return true;
}

export type DiscoverResult = readonly Installation[];
export function isDiscoverResult(value: unknown): value is DiscoverResult {
  return Array.isArray(value) && value.every(isInstallation);
}

export interface Installation {
  readonly id: string;
  readonly name?: string;
  readonly mode?: BridgeMode;
  readonly build?: string;
  readonly architecture?: string;
  readonly status?: string;
  readonly evidence?: string;
}
export function isInstallation(value: unknown): value is Installation {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["id","name","mode","build","architecture","status","evidence"].includes(key))) return false;
  if (!(isStringLength(value.id, 1, 128))) return false;
  if (value.name !== undefined && !(isStringLength(value.name, 0, 128))) return false;
  if (value.mode !== undefined && !(isBridgeMode(value.mode))) return false;
  if (value.build !== undefined && !(isStringLength(value.build, 0, 64))) return false;
  if (value.architecture !== undefined && !(isStringLength(value.architecture, 0, 16))) return false;
  if (value.status !== undefined && !(isStringLength(value.status, 0, 32))) return false;
  if (value.evidence !== undefined && !(isStringLength(value.evidence, 0, 512))) return false;
  return true;
}

export interface ConnectParams {
  readonly installationId: string;
}
export function isConnectParams(value: unknown): value is ConnectParams {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["installationId"].includes(key))) return false;
  if (!(isStringLength(value.installationId, 1, 128))) return false;
  return true;
}

export interface ConnectResult {
  readonly mode: BridgeMode;
  readonly session: Session;
}
export function isConnectResult(value: unknown): value is ConnectResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["mode","session"].includes(key))) return false;
  if (!(isBridgeMode(value.mode))) return false;
  if (!(isSession(value.session))) return false;
  return true;
}

export interface Session {
  readonly id: string;
  readonly generation: number;
}
export function isSession(value: unknown): value is Session {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["id","generation"].includes(key))) return false;
  if (!(isStringLength(value.id, 1, 64))) return false;
  if (!(isIntegerIn(value.generation, 1, 4294967295))) return false;
  return true;
}

export interface DisconnectResult {
  readonly mode: BridgeMode;
  readonly state: ConnectionState;
}
export function isDisconnectResult(value: unknown): value is DisconnectResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["mode","state"].includes(key))) return false;
  if (!(isBridgeMode(value.mode))) return false;
  if (!(isConnectionState(value.state))) return false;
  return true;
}

export interface CapabilitiesResult {
  readonly installationId: string;
  readonly version: string;
  readonly capabilities: readonly Capability[];
}
export function isCapabilitiesResult(value: unknown): value is CapabilitiesResult {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["installationId","version","capabilities"].includes(key))) return false;
  if (!(isStringLength(value.installationId, 1, 128))) return false;
  if (!(isStringLength(value.version, 1, 64))) return false;
  if (!(Array.isArray(value.capabilities) && value.capabilities.every(isCapability))) return false;
  return true;
}

export interface Capability {
  readonly name: string;
  readonly status: CapabilityStatus;
  readonly evidence: string;
}
export function isCapability(value: unknown): value is Capability {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["name","status","evidence"].includes(key))) return false;
  if (!(isStringLength(value.name, 1, 128))) return false;
  if (!(isCapabilityStatus(value.status))) return false;
  if (!(isStringLength(value.evidence, 0, 512))) return false;
  return true;
}

export const BRIDGE_METHODS = {
  "system.health": { mockOnly: false, params: "EmptyParams", result: "HealthResult" },
  "corel.discover": { mockOnly: false, params: "EmptyParams", result: "DiscoverResult" },
  "corel.connect": { mockOnly: false, params: "ConnectParams", result: "ConnectResult" },
  "corel.disconnect": { mockOnly: false, params: "EmptyParams", result: "DisconnectResult" },
  "corel.capabilities": { mockOnly: false, params: "EmptyParams", result: "CapabilitiesResult" },
  "mock.fault.crash": { mockOnly: true, params: "EmptyParams", result: "EmptyResult" },
  "mock.fault.timeout": { mockOnly: true, params: "EmptyParams", result: "EmptyResult" },
  "mock.fault.denied": { mockOnly: true, params: "EmptyParams", result: "EmptyResult" },
  "mock.fault.badResult": { mockOnly: true, params: "EmptyParams", result: "EmptyResult" },
  "mock.fault.dispatchThrow": { mockOnly: true, params: "EmptyParams", result: "EmptyResult" },
} as const;

export type BridgeMethod = keyof typeof BRIDGE_METHODS;

export function isKnownMethod(method: string): method is BridgeMethod {
  return Object.hasOwn(BRIDGE_METHODS, method);
}

export function isMockOnlyMethod(method: string): boolean {
  return isKnownMethod(method) && BRIDGE_METHODS[method].mockOnly;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isStringLength(value: unknown, minimum: number, maximum: number): boolean {
  if (typeof value !== "string") return false;
  // JSON Schema lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= minimum && length <= maximum;
}

function isIntegerIn(value: unknown, minimum: number, maximum: number): boolean {
  return typeof value === "number" && Number.isInteger(value) && value >= minimum && value <= maximum;
}

export function checkParams(method: string, value: unknown, allowMockOnly = false): boolean {
  if (!isKnownMethod(method)) return false;
  if (BRIDGE_METHODS[method].mockOnly && !allowMockOnly) return false;
  switch (method) {
    case "system.health": return isEmptyParams(value);
    case "corel.discover": return isEmptyParams(value);
    case "corel.connect": return isConnectParams(value);
    case "corel.disconnect": return isEmptyParams(value);
    case "corel.capabilities": return isEmptyParams(value);
    case "mock.fault.crash": return isEmptyParams(value);
    case "mock.fault.timeout": return isEmptyParams(value);
    case "mock.fault.denied": return isEmptyParams(value);
    case "mock.fault.badResult": return isEmptyParams(value);
    case "mock.fault.dispatchThrow": return isEmptyParams(value);
    default: return false;
  }
}

export function checkResult(method: string, value: unknown): boolean {
  switch (method) {
    case "system.health": return isHealthResult(value);
    case "corel.discover": return isDiscoverResult(value);
    case "corel.connect": return isConnectResult(value);
    case "corel.disconnect": return isDisconnectResult(value);
    case "corel.capabilities": return isCapabilitiesResult(value);
    case "mock.fault.crash": return isEmptyResult(value);
    case "mock.fault.timeout": return isEmptyResult(value);
    case "mock.fault.denied": return isEmptyResult(value);
    case "mock.fault.badResult": return isEmptyResult(value);
    case "mock.fault.dispatchThrow": return isEmptyResult(value);
    default: return false;
  }
}
