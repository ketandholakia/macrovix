import { invoke } from "@tauri-apps/api/core";
import { ZERO_REVISION } from "./workbench-api";
import { decodeBytes, encodeText, lineEndingOf, type EncodingKind, type LineEndingKind } from "./encoding";

export type Theme = "system" | "light" | "dark";
export interface Settings {
  theme: Theme;
  bridgeMode: "offline" | "mock";
}
export interface MockSession {
  mode: "mock";
  session: { id: string; generation: number };
  capabilities: { name: string; status: string; evidence: string }[];
}

export function bridgeLabel(session: MockSession | undefined): string {
  return session ? `Mock · generation ${session.session.generation}` : "Offline";
}

export const loadSettings = () => invoke<Settings>("load_settings");
export const saveSettings = (settings: Settings) => invoke<void>("save_settings", { settings });
export const startMock = () => invoke<MockSession>("connect_mock");
export const endMock = () => invoke<void>("disconnect_mock");

export const executionRun = (request: Record<string, unknown>) =>
  invoke<unknown>("execution_run", { request });
export const executionCancel = (request: { executionId: string; sessionId: string }) =>
  invoke<unknown>("execution_cancel", { request });
export const executionStatus = (projectId: string, previewRequest?: Record<string, unknown>) =>
  invoke<unknown>("execution_status", {
    request: previewRequest ? { projectId, previewRequest } : { projectId },
  });
export const debugSessionStart = (request: Record<string, unknown>) =>
  invoke<unknown>("debug_session_start", { request });
export const debugSessionStep = (request: Record<string, unknown>) =>
  invoke<unknown>("debug_session_step", { request });
export const batchRun = (request: Record<string, unknown>) =>
  invoke<unknown>("batch_run", { request });

// ─── Document read/write results (shared by both adapters) ────────────────

export interface DocumentRead {
  bytes: Uint8Array;
  revision: string;
  encoding: EncodingKind;
  lineEnding: LineEndingKind;
}

export interface EditorTab {
  documentKey: string;
  relativePath: string;
  content: string;
  dirty: boolean;
  /** The encoding the bytes were decoded with; saving re-encodes with it. */
  encoding: EncodingKind;
  lineEnding: LineEndingKind;
  /** Original bytes held in memory so an explicit encoding change can re-decode
   * losslessly instead of transcoding the already-decoded text. */
  originalBytes?: Uint8Array;
}

export type ActivityView =
  | "explorer"
  | "ai"
  | "search"
  | "settings"
  | "welcome"
  | "recovery"
  | "symbols"
  | "api"
  | "git"
  | "forms"
  | "workflows"
  | "execution";

export type OutputEntry = {
  kind: "info" | "error" | "warn";
  message: string;
  timestamp: string;
};

/** Decode + classify a document payload for the editor. */
export function toEditorRead(bytes: Uint8Array, encoding: EncodingKind): DocumentRead {
  const decoded = decodeBytes(bytes, encoding);
  return {
    bytes,
    revision: "",
    encoding,
    lineEnding: lineEndingOf(decoded.text),
  };
}

export { decodeBytes, encodeText, lineEndingOf, ZERO_REVISION };
export type { EncodingKind, LineEndingKind };
