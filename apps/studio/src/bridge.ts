import { invoke } from "@tauri-apps/api/core";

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

// ─── Workbench layout state ───────────────────────────────────────────────

export interface LayoutState {
  sidebarWidth: number;
  bottomPanelHeight: number;
  openTabs: readonly { relativePath: string; documentKey: string }[];
  activeTabKey?: string;
}

// ─── Editor session (typed test adapter until production commands are approved) ──

export interface EditorTab {
  documentKey: string;
  relativePath: string;
  content: string;
  dirty: boolean;
}

export type ActivityView = "explorer" | "search" | "settings" | "welcome";

export type OutputEntry = {
  kind: "info" | "error" | "warn";
  message: string;
  timestamp: string;
};
