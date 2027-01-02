import { StrictMode, useEffect, useMemo, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import EditorWorker from "monaco-editor/editor/editor.worker?worker";
import {
  bridgeLabel, decodeBytes, encodeText, endMock, lineEndingOf, loadSettings, saveSettings, startMock,
  type ActivityView, type EditorTab, type EncodingKind, type LineEndingKind, type MockSession, type OutputEntry,
  type Settings, type Theme,
} from "./bridge";
import { commandsForMenu, getCommand, searchCommands, type WorkbenchActions } from "./commands";
import { MockWorkbenchAdapter } from "./mock-adapter";
import { ProductionWorkbenchAdapter, type CreatedProject, type WorkbenchLayoutState } from "./workbench-api";
import { ModelRegistry, VBA_LANGUAGE_CONFIG, VBA_MONARCH_LANGUAGE } from "./editor";
import { LanguageProviders } from "./language-providers";
import type { RenameImpactResult } from "../../../packages/protocol/src/language.generated";
import { AiPanel } from "./ai/AiPanel";
import { createAiClient } from "./ai/client";
import { WorkspaceAccess } from "./access/WorkspaceAccess";
import { DiffView } from "./ai/DiffView";
import { AiController } from "./ai/model";
import { ApiBrowserPanel } from "./api-browser-panel";
import { ExecutionPanel } from "./execution/ExecutionPanel";
import { FormDesignerPanel } from "./form-designer/FormDesignerPanel";
import { GitInspectionPanel } from "./git-panel";
import { WorkflowDesignerPanel } from "./workflow-designer/WorkflowDesignerPanel";
import type { MetadataState } from "./api-browser";
import { RECORDED_NATIVE_BASELINE, nativeStatus } from "./native-status";
import { createUniquelyNamedProject } from "./project-naming";
import * as monaco from "monaco-editor";
import "./styles.css";

// Monaco workers are bundled locally by Vite — no CDN, strict CSP intact.
self.MonacoEnvironment = {
  getWorker: () => new EditorWorker(),
};

monaco.languages.register({ id: "vba" });
monaco.languages.setLanguageConfiguration("vba", VBA_LANGUAGE_CONFIG);
monaco.languages.setMonarchTokensProvider("vba", VBA_MONARCH_LANGUAGE);

// Production services are authoritative: the real adapter drives the typed,
// authorized Tauri commands. The in-memory mock adapter remains for isolated
// frontend unit tests only and is never used to fake production responses.
const adapter = import.meta.env.VITE_MOCK_WORKBENCH === "1"
  ? new MockWorkbenchAdapter()
  : new ProductionWorkbenchAdapter();

// The only provider is the offline mock; Rust owns every AI decision.
const aiController = new AiController(createAiClient());

type DirEntries = { relativePath: string; isDirectory: boolean }[];

function Workbench() {
  const [settings, setSettings] = useState<Settings>({ theme: "system", bridgeMode: "offline" });
  const [session, setSession] = useState<MockSession>();
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState("");
  const [view, setView] = useState<ActivityView>("welcome");
  const [projectName, setProjectName] = useState<string>();
  const [tabs, setTabs] = useState<EditorTab[]>([]);
  const [activeTabKey, setActiveTabKey] = useState<string>();
  interface EditorGroup {
    id: string;
    tabKeys: string[];
    activeTabKey?: string;
  }
  const [groups, setGroups] = useState<EditorGroup[]>([{ id: "g1", tabKeys: [] }]);
  const [activeGroupId, setActiveGroupId] = useState<string>("g1");
  const [groupDirection, setGroupDirection] = useState<"row" | "column">("row");
  const [groupFlex, setGroupFlex] = useState<Record<string, number>>({});
  const [sidebarWidth, setSidebarWidth] = useState(240);
  const [panelHeight, setPanelHeight] = useState(160);
  const [outputEntries, setOutputEntries] = useState<OutputEntry[]>([]);
  const [tree, setTree] = useState<Record<string, DirEntries>>({});
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [newFileName, setNewFileName] = useState("");
  const [searchPattern, setSearchPattern] = useState("");
  const [searchResults, setSearchResults] = useState<{ relativePath: string; line: number; text: string }[]>([]);
  const [symbolQuery, setSymbolQuery] = useState("");
  const [symbolResults, setSymbolResults] = useState<
    { name: string; kind: string; modulePath: string; line: number; column: number; detail: string }[]
  >([]);
  const [symbolGeneration, setSymbolGeneration] = useState<number>();
  const [renameImpact, setRenameImpact] = useState<RenameImpactResult>();
  const [renameImpactBusy, setRenameImpactBusy] = useState(false);
  // Default rendering is explicit about absent local data. User-initiated
  // browser queries use only the individually granted, path-free Rust command.
  // The WebView never reads paths or launches the extractor.
  const [metadataState] = useState<MetadataState>({
    status: "missing",
    instructions:
      "Generate a local dataset only on explicit operator request with tools/compatibility-runner/Export-ApiMetadata.ps1. The approved metadata query reads only Studio app-local api-metadata; no file path is accepted from the UI.",
  });
  /** Preview-time content, encoding and revision per file: replacement uses
   * exactly these, so any file that changed after the preview is rejected by
   * the authorized save (stale revision), never overwritten. */
  const searchPreviewRef = useRef<Map<string, { content: string; encoding: EncodingKind; revision: string }>>(new Map());
  const [replacePattern, setReplacePattern] = useState("");
  const [replacementProgress, setReplacementProgress] = useState<string>();
  const modelRegistry = useMemo(() => new ModelRegistry(), []);
  const languageProviders = useMemo(() => new LanguageProviders(modelRegistry), [modelRegistry]);
  const editorRefs = useRef<Map<string, monaco.editor.IStandaloneCodeEditor>>(new Map());
  const monacoContainerRefs = useRef<Map<string, HTMLDivElement>>(new Map());
  const viewStatesRef = useRef<Map<string, string>>(new Map());
  const cleanupRef = useRef<Map<string, () => void>>(new Map());
  const monacoRef = useRef<HTMLDivElement | null>(null);
  const restoreAttempted = useRef(false);
  /** Persisted cursor/selection per document key (restored on model attach). */
  const positionsRef = useRef<Map<string, { line: number; column: number; selectionLine?: number; selectionColumn?: number }>>(new Map());
  /** Positions captured from the live model, merged into the session snapshot. */
  const livePositionsRef = useRef<Map<string, { line: number; column: number; selectionLine?: number; selectionColumn?: number }>>(new Map());
  const newFileInputRef = useRef<HTMLInputElement | null>(null);
  const conflictDiffRef = useRef<HTMLDivElement | null>(null);
  const [palette, setPalette] = useState<{ open: boolean; query: string; index: number }>({
    open: false,
    query: "",
    index: 0,
  });
  const [applicationMenu, setApplicationMenu] = useState<string>();
  const [contextMenu, setContextMenu] = useState<
    { kind: "explorer" | "tab"; relativePath: string; documentKey: string; x: number; y: number } | undefined
  >();
  const [recoveryEntries, setRecoveryEntries] = useState<
    {
      bufferId: string;
      relativePath: string;
      savedUtc: string;
      content: string;
      encoding: string;
      lineEnding: string;
      diskChanged: boolean | null;
    }[]
  >([]);
  const [conflict, setConflict] = useState<
    | { relativePath: string; editorContent: string; diskContent: string; diskRevision: string; reason: string }
    | undefined
  >();

  useEffect(() => {
    let active = true;
    loadSettings()
      .then((value) => { if (active) setSettings(value); })
      .catch(() => { if (active) setError("Settings could not be loaded."); })
      .finally(() => { if (active) setBusy(false); });
    return () => { active = false; };
  }, []);

  useEffect(() => { document.documentElement.dataset.theme = settings.theme; }, [settings.theme]);

  // Monaco theme follows the app theme, including live system changes.
  useEffect(() => {
    const mql = window.matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      monaco.editor.setTheme(
        settings.theme === "dark" || (settings.theme === "system" && mql.matches) ? "vs-dark" : "vs",
      );
    };
    apply();
    mql.addEventListener("change", apply);
    return () => mql.removeEventListener("change", apply);
  }, [settings.theme]);

  function addOutputEntry(kind: OutputEntry["kind"], message: string) {
    setOutputEntries((prev) => [...prev.slice(-199), { kind, message, timestamp: new Date().toISOString() }]);
  }

  async function loadChildren(dir: string) {
    const entries = await adapter.listDirectory(dir);
    setTree((prev) => ({ ...prev, [dir]: entries }));
    return entries;
  }

  /** Drop every piece of state that belongs to the previous project. Documents
   * are keyed by relative path, so anything left over (for example the model
   * for src/main.bas) would be shown and saved as the new project's file. */
  function resetProjectState() {
    for (const cleanup of cleanupRef.current.values()) cleanup();
    cleanupRef.current.clear();
    for (const editor of editorRefs.current.values()) editor.dispose();
    editorRefs.current.clear();
    modelRegistry.disposeAll();
    viewStatesRef.current.clear();
    positionsRef.current.clear();
    livePositionsRef.current.clear();
    searchPreviewRef.current.clear();
    setTabs([]);
    setActiveTabKey(undefined);
    setGroups([{ id: "g1", tabKeys: [] }]);
    setActiveGroupId("g1");
    setTree({});
    setSearchResults([]);
    setReplacementProgress(undefined);
    setSymbolResults([]);
    setSymbolGeneration(undefined);
    setRenameImpact(undefined);
    setRecoveryEntries([]);
    setConflict(undefined);
  }

  async function createProject() {
    // Recovery buffers are only offered for the most recent project, so leaving
    // unsaved documents behind would strand them.
    if (tabs.some((tab) => tab.dirty)) {
      setError("Save or close your unsaved documents before creating a new project.");
      return;
    }
    setBusy(true);
    setError("");
    try {
      const recent = adapter instanceof MockWorkbenchAdapter
        ? []
        : await adapter.recentProjects().catch(() => []);
      const { name, created } = await createUniquelyNamedProject(
        (candidate): Promise<CreatedProject | void> => adapter.createProject(candidate),
        recent.map((project) => project.name),
      );
      // Reset before the next await so no pending persistence timer can write
      // the previous project's tabs into the new project.
      resetProjectState();
      if (created) languageProviders.attachProject(created.projectId);
      setProjectName(name);
      await loadChildren("");
      await loadChildren("src");
      setExpanded(new Set(["", "src"]));
      addOutputEntry("info", `Project "${name}" created.`);
      setView("explorer");
    } catch {
      setError("The project could not be created.");
    } finally {
      setBusy(false);
    }
  }

  // Startup restore: reopen the most recent project with its persisted editor
  // session and layout. Runs once; a production-only adapter requirement.
  useEffect(() => {
    if (busy || restoreAttempted.current) return;
    if (adapter instanceof MockWorkbenchAdapter) return;
    restoreAttempted.current = true;
    (async () => {
      try {
        const recent = await adapter.recentProjects();
        const latest = recent[0];
        if (!latest) return;
        adapter.openProject(latest.projectId);
        languageProviders.attachProject(latest.projectId);
        setProjectName(latest.name);
        await loadChildren("");
        setExpanded(new Set([""]));
        const state = await adapter.projectState(latest.projectId);
        if (state.layout?.sidebarWidth) setSidebarWidth(state.layout.sidebarWidth);
        if (state.layout?.bottomPanelHeight) setPanelHeight(state.layout.bottomPanelHeight);
        const session = state.session ?? state.layout;
        if (session) {
          for (const position of session.editorPositions ?? []) {
            positionsRef.current.set(position.documentKey.toLowerCase(), {
              line: position.line,
              column: position.column,
              ...(position.selectionLine ? { selectionLine: position.selectionLine, selectionColumn: position.selectionColumn } : {}),
            });
          }
          for (const viewState of session.editorViewStates ?? []) {
            viewStatesRef.current.set(
              `${viewState.groupId}:${viewState.documentKey.toLowerCase()}`,
              viewState.state,
            );
          }
          // Restore the persisted group arrangement (shared models, per-group
          // active document); fall back to one group when none was persisted.
          const restoredGroups = (session.editorGroups ?? []).filter(
            (group) => group.tabs.length > 0,
          );
          if (restoredGroups.length > 0) {
            const groupIds = restoredGroups.map((_, index) => `rg${index}`);
            const mappedGroups: EditorGroup[] = restoredGroups.map((group, index) => ({
              id: groupIds[index] ?? `rg${index}`,
              tabKeys: group.tabs.map((tab) => tab.documentKey.toLowerCase()),
              ...(group.activeTabKey ? { activeTabKey: group.activeTabKey.toLowerCase() } : {}),
            }));
            setGroups(mappedGroups);
            const activeIndex = restoredGroups.findIndex(
              (group) => group.activeTabKey?.toLowerCase() === session.activeTabKey?.toLowerCase(),
            );
            const activeId = groupIds[activeIndex >= 0 ? activeIndex : 0];
            if (activeId) setActiveGroupId(activeId);
          }
          const restored: EditorTab[] = [];
          for (const tab of session.openTabs) {
            try {
              const read = await adapter.readDocument(tab.relativePath);
              const decoded = decodeBytes(read.bytes, read.encoding);
              const key = tab.relativePath.toLowerCase();
              modelRegistry.getOrCreate(key, tab.relativePath, decoded.text, read.lineEnding);
              restored.push({
                documentKey: key,
                relativePath: tab.relativePath,
                content: decoded.text,
                dirty: false,
                encoding: read.encoding,
                lineEnding: read.lineEnding,
                originalBytes: read.bytes,
              });
            } catch {
              // The file no longer exists; the session entry is skipped.
            }
          }
          setTabs(restored);
          if (session.activeTabKey) {
            setActiveTabKey(session.activeTabKey.toLowerCase());
          } else {
            setActiveTabKey(restored.at(-1)?.documentKey);
          }
          setView("explorer");
          addOutputEntry("info", `Reopened "${latest.name}" with ${restored.length} document(s).`);
        }
      } catch {
        // No project, no authorization or an offline store: stay on welcome.
      }
    })();
  }, [busy, adapter, modelRegistry]);

  // Debounced recovery snapshots for unsaved documents: every dirty document
  // persists its content + encoding + disk revision so an unexpected
  // termination can restore it. A successful save deletes the buffer (the
  // content is on disk); closing a project never deletes recovery data.
  useEffect(() => {
    if (adapter instanceof MockWorkbenchAdapter) return;
    if (!adapter.currentProjectId) return;
    const handle = window.setTimeout(() => {
      void (async () => {
        for (const tab of tabs) {
          if (!tab.dirty) continue;
          const diskRevision = adapter.diskRevisionOf(tab.documentKey);
          const fingerprint = diskRevision.startsWith("mvxrev-") ? diskRevision.slice(7) : "0".repeat(64);
          const isNew = diskRevision === "mvxrev-0000000000000000000000000000000000000000000000000000000000000000";
          try {
            await adapter.saveRecoveryBuffer({
              bufferId: tab.documentKey.slice(0, 64),
              relativePath: tab.relativePath,
              isNewDocument: isNew,
              revision: diskRevision,
              sourceSha256: fingerprint,
              encoding: tab.encoding,
              hasBom: tab.encoding === "utf-8-bom",
              lineEnding: tab.lineEnding,
              content: tab.content,
              savedUtc: new Date().toISOString(),
            });
          } catch {
            addOutputEntry("warn", `Recovery snapshot for ${tab.relativePath} could not be persisted.`);
          }
        }
      })();
    }, 800);
    return () => window.clearTimeout(handle);
  }, [adapter, tabs]);

  // A successful save removes the now-redundant recovery buffer (done in the
  // save path, not on every tab change — the startup restore must never delete
  // recovery data for documents whose disk content lacks the unsaved edits).

  // Debounced editor-session persistence (tabs + active document).
  useEffect(() => {
    if (adapter instanceof MockWorkbenchAdapter) return;
    if (!adapter.currentProjectId) return;
    const handle = window.setTimeout(() => {
      const positions = tabs
        .map((tab) => {
          const live = livePositionsRef.current.get(tab.documentKey);
          return live
            ? { documentKey: tab.documentKey, line: live.line, column: live.column, ...(live.selectionLine ? { selectionLine: live.selectionLine, selectionColumn: live.selectionColumn } : {}) }
            : null;
        })
        .filter((position): position is NonNullable<typeof position> => position !== null);
      const layout: WorkbenchLayoutState = {
        openTabs: tabs.map((tab) => ({ documentKey: tab.documentKey, relativePath: tab.relativePath })),
        ...(activeTabKey ? { activeTabKey } : {}),
        editorPositions: positions,
        editorGroups: groups.map((group) => ({
          tabs: group.tabKeys
            .map((key) => tabs.find((tab) => tab.documentKey === key))
            .filter((tab): tab is EditorTab => tab !== undefined)
            .map((tab) => ({ documentKey: tab.documentKey, relativePath: tab.relativePath })),
          ...(group.activeTabKey ? { activeTabKey: group.activeTabKey } : {}),
        })),
        editorViewStates: [...viewStatesRef.current.entries()]
          .map(([stateKey, state]) => {
            const separator = stateKey.indexOf(":");
            return {
              documentKey: stateKey.slice(separator + 1),
              groupId: stateKey.slice(0, separator),
              state,
            };
          }),
      };
      adapter.saveEditorSession(layout).catch(() => {
        addOutputEntry("warn", "The editor session could not be persisted.");
      });
    }, 400);
    return () => window.clearTimeout(handle);
  }, [adapter, tabs, activeTabKey]);

  // Debounced layout persistence (dimensions + tab list).
  useEffect(() => {
    if (adapter instanceof MockWorkbenchAdapter) return;
    if (!adapter.currentProjectId) return;
    const handle = window.setTimeout(() => {
      const layout: WorkbenchLayoutState = {
        sidebarWidth,
        bottomPanelHeight: panelHeight,
        openTabs: tabs.map((tab) => ({ documentKey: tab.documentKey, relativePath: tab.relativePath })),
        ...(activeTabKey ? { activeTabKey } : {}),
      };
      adapter.saveLayout(layout).catch(() => {
        addOutputEntry("warn", "The layout could not be persisted.");
      });
    }, 400);
    return () => window.clearTimeout(handle);
  }, [adapter, tabs, activeTabKey, sidebarWidth, panelHeight]);

  async function createFile() {
    const name = newFileName.trim();
    if (!name) return;
    const relative = tree[""]?.some((entry) => !entry.isDirectory && entry.relativePath.split("/").pop() === name)
      ? `src/${name}`
      : `src/${name}`;
    setBusy(true);
    setError("");
    try {
      await adapter.saveDocument(relative, new TextEncoder().encode(""));
      setNewFileName("");
      await loadChildren("");
      await openFile(relative);
      addOutputEntry("info", `Created ${relative}.`);
    } catch {
      setError(`The file "${relative}" could not be created.`);
    } finally {
      setBusy(false);
    }
  }

  /** Bounded workspace symbol search through the authorized language command. */
  async function runSymbolSearch() {
    if (adapter instanceof MockWorkbenchAdapter) return;
    setBusy(true);
    setError("");
    setSymbolResults([]);
    try {
      const result = await languageProviders.workspaceSymbols(symbolQuery);
      if (!result) {
        addOutputEntry("warn", "Symbol index was superseded; search again.");
        return;
      }
      setSymbolResults(
        result.symbols.map((symbol) => ({
          name: symbol.name,
          kind: symbol.kind,
          modulePath: symbol.modulePath,
          line: symbol.span.startLine,
          column: symbol.span.startColumn,
          detail: symbol.detail,
        })),
      );
      setSymbolGeneration(result.generation);
      setRenameImpact(undefined);
      if (result.truncated) {
        addOutputEntry("warn", "Workspace symbol results were truncated at the approved bound.");
      }
    } catch {
      setError("The workspace symbol search failed.");
    } finally {
      setBusy(false);
    }
  }

  async function runRenameImpact(symbol: {
    name: string; modulePath: string; line: number; column: number;
  }) {
    if (symbolGeneration === undefined || adapter instanceof MockWorkbenchAdapter) return;
    setRenameImpactBusy(true);
    setRenameImpact(undefined);
    setError("");
    try {
      const result = await languageProviders.renameImpact({
        relativePath: symbol.modulePath,
        symbolName: symbol.name,
        declarationLine: symbol.line,
        declarationColumn: symbol.column + 1,
        indexGeneration: symbolGeneration,
      });
      if (!result) {
        setError("Rename impact analysis is unavailable in the mock workbench.");
        return;
      }
      setRenameImpact(result);
    } catch {
      setError("Rename impact analysis failed. No source was changed.");
    } finally {
      setRenameImpactBusy(false);
    }
  }

  /** Jump to a symbol: open its document and reveal the declaration line. */
  async function jumpToSymbol(modulePath: string, line: number) {
    await openFile(modulePath);
    const documentKey = modulePath.toLowerCase();
    const docModel = modelRegistry.get(documentKey);
    if (docModel) {
      for (const editor of editorRefs.current.values()) {
        if (editor.getModel() === docModel.model) {
          editor.revealLineInCenter(line);
          editor.setPosition({ lineNumber: line, column: 1 });
        }
      }
    }
  }

  /** Bounded workspace search through the authorized read-only commands. */
  async function runSearch() {
    const pattern = searchPattern.toLowerCase();
    if (!pattern) return;
    setBusy(true);
    setError("");
    setSearchResults([]);
    searchPreviewRef.current.clear();
    try {
      const MAX_FILES = 64;
      const MAX_BYTES = 256 * 1024;
      const results: { relativePath: string; line: number; text: string }[] = [];
      const queue = [""];
      let visited = 0;
      while (queue.length > 0 && visited < MAX_FILES && results.length < 20) {
        const current = queue.shift()!;
        const entries = tree[current] ?? (await adapter.listDirectory(current));
        setTree((prev) => ({ ...prev, [current]: entries }));
        for (const entry of entries) {
          if (entry.isDirectory) {
            if (queue.length < 16) queue.push(entry.relativePath);
            continue;
          }
          if (visited >= MAX_FILES) break;
          visited += 1;
          if (!/\.(bas|cls|frm|md|json|txt)$/i.test(entry.relativePath)) continue;
          const read = await adapter.readDocument(entry.relativePath);
          if (read.bytes.length > MAX_BYTES) continue;
          const text = new TextDecoder().decode(read.bytes);
          searchPreviewRef.current.set(entry.relativePath, {
            content: text,
            encoding: read.encoding,
            revision: read.revision,
          });
          const lines = text.split(/\r\n|\n|\r/);
          for (let index = 0; index < lines.length; index += 1) {
            const line = lines[index];
            if (line !== undefined && line.toLowerCase().includes(pattern)) {
              results.push({
                relativePath: entry.relativePath,
                line: index + 1,
                text: line.trim(),
              });
              if (results.length >= 20) break;
            }
          }
          if (results.length >= 20) break;
        }
      }
      setSearchResults(results);
      addOutputEntry("info", `Searched ${visited} file(s); ${results.length} match(es).`);
    } catch {
      setError("The workspace search could not be completed.");
    } finally {
      setBusy(false);
    }
  }

  /** Controlled replacement: transform the PREVIEW content and save with the
   * PREVIEW revision through the authorized service. Any file that changed
   * after the preview fails with a stale-revision conflict — a fresh re-read
   * is never substituted for the preview revision. Binary resources (.frx)
   * are excluded. Each file is an independent atomic, revision-checked
   * operation; partial outcomes are reported individually (no workspace-wide
   * transaction is claimed). */
  async function runReplacement() {
    const pattern = searchPattern;
    if (!pattern) return;
    const confirmed = window.confirm(
      `Replace "${pattern}" with "${replacePattern}" in the matched files? Each file is saved independently with the revision captured at search time; files modified since the preview are rejected and reported.`,
    );
    if (!confirmed) {
      setReplacementProgress("Replacement cancelled.");
      addOutputEntry("info", "Replacement cancelled.");
      return;
    }
    setBusy(true);
    setError("");
    const results: string[] = [];
    let replaced = 0;
    let refused = 0;
    try {
      for (const relativePath of [...new Set(searchResults.map((result) => result.relativePath))]) {
        if (/\.frx$/i.test(relativePath)) {
          results.push(`${relativePath}: skipped (binary resource)`);
          continue;
        }
        const preview = searchPreviewRef.current.get(relativePath);
        if (!preview) {
          results.push(`${relativePath}: skipped (no preview content)`);
          refused += 1;
          continue;
        }
        try {
          if (!preview.content.toLowerCase().includes(pattern.toLowerCase())) {
            results.push(`${relativePath}: skipped (changed since preview)`);
            refused += 1;
            continue;
          }
          const updated = preview.content.replaceAll(pattern, replacePattern);
          const encoded = encodeText(updated, preview.encoding);
          if (encoded.unrepresentable.length > 0) {
            results.push(`${relativePath}: FAILED (unrepresentable characters for ${preview.encoding})`);
            refused += 1;
            continue;
          }
          await (adapter instanceof MockWorkbenchAdapter ? adapter.saveDocument(relativePath, encoded.bytes) : adapter.saveDocumentWithRevision(relativePath, encoded.bytes, preview.revision));
          results.push(`${relativePath}: replaced`);
          replaced += 1;
        } catch (error) {
          const message = String(error);
          if (message.includes("changed on disk")) {
            results.push(`${relativePath}: FAILED (stale revision — the file changed after the preview; external content preserved)`);
          } else if (message.includes("authorization")) {
            results.push(`${relativePath}: FAILED (workbench write authorization not active)`);
          } else {
            results.push(`${relativePath}: FAILED (${message.slice(0, 60)})`);
          }
          refused += 1;
        }
      }
      setReplacementProgress(`${replaced} file(s) replaced, ${refused} skipped/failed.`);
      addOutputEntry("info", `Replacement: ${replaced} replaced, ${refused} skipped/failed.`);
      await loadChildren("");
      await loadChildren("src");
    } finally {
      setBusy(false);
    }
  }

  async function deleteFile(relativePath: string) {
    if (!window.confirm(`Delete "${relativePath}"? This cannot be undone.`)) return;
    setBusy(true);
    setError("");
    try {
      await adapter.delete(relativePath);
      await loadChildren("");
      await loadChildren("src");
      const key = relativePath.toLowerCase();
      if (tabs.some((tab) => tab.documentKey === key)) closeTab(key);
      addOutputEntry("info", `Deleted ${relativePath}.`);
    } catch (error) {
      setError(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function renameFile(relativePath: string) {
    const target = window.prompt(`Rename or move "${relativePath}" to (workspace-relative path):`, relativePath);
    if (!target || target === relativePath) return;
    setBusy(true);
    setError("");
    try {
      await adapter.rename(relativePath, target);
      await loadChildren("");
      await loadChildren("src");
      const oldKey = relativePath.toLowerCase();
      const newKey = target.toLowerCase();
      if (oldKey !== newKey && tabs.some((tab) => tab.documentKey === oldKey)) {
        setTabs((prev) =>
          prev.map((tab) =>
            tab.documentKey === oldKey ? { ...tab, documentKey: newKey, relativePath: target } : tab,
          ),
        );
        if (activeTabKey === oldKey) setActiveTabKey(newKey);
      }
      addOutputEntry("info", `Renamed ${relativePath} to ${target}.`);
    } catch (error) {
      setError(String(error));
    } finally {
      setBusy(false);
    }
  }

  function focusNewFileInput() {
    setView("explorer");
    window.setTimeout(() => newFileInputRef.current?.focus(), 50);
  }

  /** Split the active group: a new group opens beside (right) or below. */
  function splitEditor(direction: "row" | "column") {
    const newId = `g${groups.length + 1}-${Date.now().toString(36)}`;
    setGroupDirection(direction);
    setGroups((prev) => [
      ...prev,
      { id: newId, tabKeys: activeTabKey ? [activeTabKey] : [], ...(activeTabKey ? { activeTabKey } : {}) },
    ]);
    if (activeTabKey) setActiveTabKey(activeTabKey);
    setActiveGroupId(newId);
    addOutputEntry("info", `Split editor ${direction === "row" ? "right" : "down"}: group ${newId}.`);
  }

  function closeEditorGroup(groupId: string) {
    if (groups.length <= 1) {
      addOutputEntry("warn", "The last editor group cannot be closed.");
      return;
    }
    const editor = editorRefs.current.get(groupId);
    editor?.dispose();
    editorRefs.current.delete(groupId);
    cleanupRef.current.get(groupId)?.();
    cleanupRef.current.delete(groupId);
    setGroups((prev) => prev.filter((group) => group.id !== groupId));
    if (activeGroupId === groupId) {
      const remaining = groups.find((group) => group.id !== groupId);
      if (remaining) {
        setActiveGroupId(remaining.id);
        setActiveTabKey(remaining.activeTabKey);
      }
    }
    addOutputEntry("info", `Closed editor group ${groupId}.`);
  }

  /** Move the active document to the next editor group (shared model). */
  function moveTabToOtherGroup(documentKey?: string) {
    const key = documentKey ?? activeTabKey;
    if (!key) return;
    const sourceIndex = groups.findIndex((group) => group.tabKeys.includes(key));
    if (sourceIndex < 0) return;
    const source = groups[sourceIndex];
    if (!source) return;
    const target = groups[(sourceIndex + 1) % groups.length];
    if (!target || target.id === source.id) return;
    setGroups((prev) =>
      prev.map((group): EditorGroup => {
        if (group.id === source.id) {
          const tabKeys = group.tabKeys.filter((entry) => entry !== key);
          if (group.activeTabKey === key) {
            return tabKeys.at(-1)
              ? { id: group.id, tabKeys, activeTabKey: tabKeys.at(-1) as string }
              : { id: group.id, tabKeys };
          }
          return { id: group.id, tabKeys, activeTabKey: group.activeTabKey as string };
        }
        if (group.id === target.id) {
          return { id: group.id, tabKeys: [...group.tabKeys, key], activeTabKey: key };
        }
        return group;
      }),
    );
    setActiveGroupId(target.id);
    setActiveTabKey(key);
  }

  /** Mount the Monaco diff editor whenever a conflict dialog opens. */
  useEffect(() => {
    if (!conflict) return;
    const container = conflictDiffRef.current;
    if (!container) return;
    const diff = monaco.editor.createDiffEditor(container, {
      readOnly: true,
      renderSideBySide: true,
      automaticLayout: true,
    });
    diff.setModel({
      original: monaco.editor.createModel(conflict.diskContent, "plaintext"),
      modified: monaco.editor.createModel(conflict.editorContent, "plaintext"),
    });
    return () => {
      const original = diff.getOriginalEditor().getModel();
      const modified = diff.getModifiedEditor().getModel();
      original?.dispose();
      modified?.dispose();
      diff.dispose();
    };
  }, [conflict]);

  async function resolveConflictReload(entry: { relativePath: string; diskContent: string }) {
    if (!window.confirm(`Reload "${entry.relativePath}" from disk? Unsaved editor content not copied elsewhere is discarded.`)) return;
    const key = entry.relativePath.toLowerCase();
    const model = modelRegistry.get(key);
    if (model) {
      model.model.setValue(entry.diskContent);
      modelRegistry.markSaved(key, entry.diskContent);
    }
    setTabs((prev) =>
      prev.map((tab) =>
        tab.documentKey === key ? { ...tab, content: entry.diskContent, dirty: false } : tab,
      ),
    );
    setConflict(undefined);
    addOutputEntry("info", `Reloaded ${entry.relativePath} from disk.`);
    editorRefs.current.get(activeGroupId)?.focus();
  }

  /** Load recovery buffers and classify each against the current disk revision. */
  async function loadRecovery() {
    if (adapter instanceof MockWorkbenchAdapter || !adapter.currentProjectId) {
      setRecoveryEntries([]);
      return;
    }
    try {
      const state = await adapter.projectState(adapter.currentProjectId);
      const entries: {
        bufferId: string;
        relativePath: string;
        savedUtc: string;
        content: string;
        encoding: string;
        lineEnding: string;
        diskChanged: boolean | null;
      }[] = [];
      for (const buffer of state.recoveryBuffers) {
        let diskChanged: boolean | null = null;
        try {
          const read = await adapter.readDocument(buffer.relativePath);
          // The buffer's revision token is exactly its stored fingerprint; a
          // differing current token means the disk version changed since then.
          diskChanged = read.revision !== buffer.revision;
        } catch {
          diskChanged = null; // the document does not exist on disk anymore
        }
        entries.push({
          bufferId: buffer.bufferId,
          relativePath: buffer.relativePath,
          savedUtc: buffer.savedUtc,
          content: buffer.content,
          encoding: buffer.encoding,
          lineEnding: buffer.lineEnding,
          diskChanged,
        });
      }
      setRecoveryEntries(entries);
    } catch {
      setRecoveryEntries([]);
      setError("Recovery state could not be loaded.");
    }
  }

  function restoreRecovery(
    bufferId: string,
    relativePath: string,
    content: string,
    encoding: EncodingKind,
    lineEnding: LineEndingKind,
  ) {
    const key = relativePath.toLowerCase();
    const model = modelRegistry.getOrCreate(key, relativePath, content, lineEnding);
    // The model may already exist (startup restore opened the disk version):
    // applying the recovered content must win over the disk text.
    model.model.setValue(content);
    modelRegistry.markUnsaved(key);
    setTabs((prev) =>
      prev.some((tab) => tab.documentKey === key)
        ? prev.map((tab) =>
            tab.documentKey === key
              ? { ...tab, content, dirty: true, encoding, lineEnding }
              : tab,
          )
        : [...prev, {
            documentKey: key,
            relativePath,
            content,
            dirty: true,
            encoding,
            lineEnding,
          }],
    );
    setActiveTabKey(key);
    addOutputEntry(
      "info",
      `Restored recovery buffer for ${relativePath} as unsaved ${encoding} content (saving writes ${encoding} bytes).`,
    );
  }

  async function discardRecovery(bufferId: string, relativePath: string) {
    if (!window.confirm(`Discard the recovery buffer for "${relativePath}"? Unsaved content is permanently removed.`)) return;
    try {
      if (!(adapter instanceof MockWorkbenchAdapter)) {
        await adapter.discardRecovery(bufferId);
      }
      await loadRecovery();
      addOutputEntry("info", `Discarded recovery buffer ${bufferId}.`);
    } catch (error) {
      setError(String(error));
    }
  }

  const activeTab = tabs.find((entry) => entry.documentKey === activeTabKey);

  // Also while the panel is closed, so a request for the old project is cancelled at once.
  const aiProjectId = adapter instanceof ProductionWorkbenchAdapter ? adapter.currentProjectId : undefined;
  useEffect(() => aiController.setProject(aiProjectId), [aiProjectId]);

  const registryActions = useMemo(    () => ({
      hasProject: () => Boolean(projectName),
      hasActiveDocument: () => Boolean(activeTabKey),
      hasDirtyDocuments: () => tabs.some((tab) => tab.dirty),
      openDocuments: () => tabs.map((tab) => ({ documentKey: tab.documentKey, relativePath: tab.relativePath })),
      run: (action: string, argument?: string) => {
        switch (action) {
          case "createProject":
            return createProject();
          case "focusNewFile":
            return focusNewFileInput();
          case "saveActive":
            return saveActiveFile();
          case "closeTab":
            return closeTab(argument ?? activeTabKey ?? "");
          case "deleteFile":
            return void deleteFile(argument ?? "");
          case "renameFile":
            return void renameFile(argument ?? "");
          case "showView":
            return setView((argument ?? "welcome") as ActivityView);
          case "splitEditor":
            return splitEditor(argument === "column" ? "column" : "row");          case "closeGroup":
            return closeEditorGroup(activeGroupId);
          case "moveTabToOtherGroup":
            return moveTabToOtherGroup(argument);
          default:
            throw new Error(`Unknown action: ${action}`);
        }
      },
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [projectName, activeTabKey, tabs, activeGroupId, groups, groupDirection],
  );

  /** After the AI writes a file, show it. Unsaved text is never replaced. */
  async function reloadWritten(relativePath: string) {
    const key = relativePath.toLowerCase();
    const open = modelRegistry.get(key);
    const tab = tabs.find((entry) => entry.documentKey === key);
    if (!open || !tab) return;
    if (modelRegistry.isDirty(key)) {
      // Not re-read: saving the old text must still be refused as a conflict.
      addOutputEntry("warn", `${open.relativePath} changed on disk; your unsaved edits were kept.`);
      return;
    }
    try {
      const read = await adapter.readDocument(open.relativePath);
      const content = decodeBytes(read.bytes, tab.encoding).text;
      modelRegistry.markSaved(key, content);
      open.model.setValue(content);
      setTabs((prev) =>
        prev.map((entry) =>
          entry.documentKey === key ? { ...entry, content, dirty: false, originalBytes: read.bytes } : entry,
        ),
      );
    } catch {
      setError(`"${open.relativePath}" was changed but could not be reloaded. Close and reopen it.`);
    }
  }
  useEffect(() => {
    aiController.onApplied = (path) => void reloadWritten(path);
  });

  async function openFile(relativePath: string, forceEncoding?: EncodingKind, targetGroupId?: string) {
    try {
      const read = await adapter.readDocument(relativePath);
      const encoding: EncodingKind = forceEncoding ?? read.encoding;
      const decoded = decodeBytes(read.bytes, encoding);
      const key = relativePath.toLowerCase();
      modelRegistry.getOrCreate(key, relativePath, decoded.text, read.lineEnding);
      setTabs((prev) =>
        prev.some((tab) => tab.documentKey === key)
          ? prev
          : [...prev, {
              documentKey: key,
              relativePath,
              content: decoded.text,
              dirty: false,
              encoding,
              lineEnding: read.lineEnding,
              originalBytes: read.bytes,
            }],
      );
      const groupId = targetGroupId ?? activeGroupId;
      activateTab(groupId, key);
      if (decoded.replacementCount > 0) {
        addOutputEntry(
          "warn",
          `${relativePath}: ${decoded.replacementCount} byte(s) could not be decoded with ${encoding}; the text view is approximate.`,
        );
      }
    } catch {
      setError(`The file "${relativePath}" could not be opened.`);
    }
  }

  function activateTab(groupId: string, key?: string) {
    setActiveGroupId(groupId);
    setActiveTabKey(key);
    setGroups((prev) =>
      prev.map((group): EditorGroup => {
        if (group.id !== groupId) return group;
        if (!key) return { id: group.id, tabKeys: group.tabKeys };
        return group.tabKeys.includes(key)
          ? { id: group.id, tabKeys: group.tabKeys, activeTabKey: key }
          : { id: group.id, tabKeys: [...group.tabKeys, key], activeTabKey: key };
      }),
    );
  }

  function closeTab(documentKey: string) {
    if (modelRegistry.isDirty(documentKey)) {
      addOutputEntry("warn", `Closed "${documentKey}" with unsaved changes discarded (mock adapter).`);
    }
    // Do not dispose the model while another group still shows it.
    const stillVisible = groups.some(
      (group) => group.id !== activeGroupId && group.tabKeys.includes(documentKey),
    );
    if (!stillVisible) {
      // Clear language markers and pending analysis before the model dies.
      const docModel = modelRegistry.get(documentKey);
      if (docModel) languageProviders.clearDocument(docModel);
      modelRegistry.dispose(documentKey);
    }
    setGroups((prev) =>
      prev.map((group) => {
        if (!group.tabKeys.includes(documentKey)) return group;
        const tabKeys = group.tabKeys.filter((key) => key !== documentKey);
        const nextActive = group.activeTabKey === documentKey ? tabKeys.at(-1) : group.activeTabKey;
        return {
          id: group.id,
          tabKeys,
          ...(nextActive ? { activeTabKey: nextActive } : {}),
        };
      }),
    );
    setTabs((prev) => {
      const remaining = prev.filter((tab) => tab.documentKey !== documentKey);
      if (activeTabKey === documentKey) {
        setActiveTabKey(remaining.at(-1)?.documentKey);
      }
      return remaining;
    });
  }

  // Per-group Monaco editors. The model registry owns model lifetime; each
  // group owns one editor widget, and view state (cursor/selection/scroll) is
  // saved/restored per (group, document) so shared models keep independent
  // view state across groups.
  useEffect(() => {
    for (const group of groups) {
      const container = monacoContainerRefs.current.get(group.id);
      if (!container) continue;
      const activeKey = group.activeTabKey;
      const activeTab = tabs.find((tab) => tab.documentKey === activeKey);
      const existingEditor = editorRefs.current.get(group.id);
      if (!activeTab || !activeKey) {
        if (existingEditor) {
          existingEditor.dispose();
          editorRefs.current.delete(group.id);
        }
        continue;
      }
      // Preserve the outgoing editor's view state before switching models.
      if (existingEditor && existingEditor.getModel()?.uri.toString() !== modelRegistry.getOrCreate(activeKey, activeTab.relativePath, activeTab.content, activeTab.lineEnding).model.uri.toString()) {
        const outgoingKey = existingEditor.getModel()?.uri.path.replace(/^\//, "").toLowerCase();
        if (outgoingKey) {
          viewStatesRef.current.set(
            `${group.id}:${outgoingKey}`,
            JSON.stringify(existingEditor.saveViewState()),
          );
        }
      }
      const docModel = modelRegistry.getOrCreate(activeKey, activeTab.relativePath, activeTab.content, activeTab.lineEnding);
      let editor = editorRefs.current.get(group.id);
      if (!editor) {
        editor = monaco.editor.create(container, {
          model: docModel.model,
          minimap: { enabled: false },
          fontSize: 14,
          automaticLayout: true,
        });
        editorRefs.current.set(group.id, editor);
      } else if (editor.getModel() !== docModel.model) {
        editor.setModel(docModel.model);
      }
      // Restore the persisted view state (cursor/selection/scroll) for this
      // group/document pair.
      const stateKey = `${group.id}:${activeKey}`;
      const persistedState = viewStatesRef.current.get(stateKey);
      if (persistedState) {
        try {
          editor.restoreViewState(JSON.parse(persistedState));
        } catch {
          // Obsolete or malformed view state is ignored safely.
        }
      }
      const subscription = docModel.model.onDidChangeContent(() => {
        const dirty = modelRegistry.isDirty(activeKey);
        // Keep tab.content in sync so recovery snapshots and the session
        // persistence always carry the current unsaved text.
        const content = docModel.model.getValue();
        setTabs((prev) =>
          prev.map((tab) =>
            tab.documentKey === activeKey ? { ...tab, dirty, content } : tab,
          ),
        );
        // Language intelligence runs fully offline over the authoritative
        // unsaved buffer (identical content is never rescheduled).
        languageProviders.scheduleAnalysis(docModel);
      });
      const cursorSubscription = editor.onDidChangeCursorPosition(() => {
        const position = editor!.getPosition();
        const selection = editor!.getSelection();
        if (!position) return;
        livePositionsRef.current.set(activeKey, {
          line: position.lineNumber,
          column: position.column,
          ...(selection && !selection.isEmpty()
            ? { selectionLine: selection.endLineNumber, selectionColumn: selection.endColumn }
            : {}),
        });
      });
      // Apply a persisted cursor/selection once per restore.
      const persisted = positionsRef.current.get(activeKey);
      if (persisted) {
        positionsRef.current.delete(activeKey);
        editor.setPosition({ lineNumber: persisted.line, column: persisted.column });
        if (persisted.selectionLine && persisted.selectionColumn) {
          editor.setSelection({
            startLineNumber: persisted.selectionLine,
            startColumn: persisted.selectionColumn,
            endLineNumber: persisted.line,
            endColumn: persisted.column,
          });
        }
        editor.revealLineInCenter(persisted.line);
      }
      // Cleanup only detaches subscriptions; the editor widget persists with
      // its group and is disposed when the group closes or unmounts.
      const editorInstance = editor;
      cleanupRef.current.set(group.id, () => {
        subscription.dispose();
        cursorSubscription.dispose();
        void editorInstance;
      });
    }
  }, [groups, tabs, modelRegistry, activeGroupId]);

  // Dispose every editor widget and its subscriptions on unmount.
  useEffect(() => {
    return () => {
      for (const cleanup of cleanupRef.current.values()) cleanup();
      for (const editor of editorRefs.current.values()) editor.dispose();
      editorRefs.current.clear();
    };
  }, []);

  function updateModelContent(documentKey: string) {
    const docModel = modelRegistry.get(documentKey);
    if (!docModel) return;
    const content = docModel.model.getValue();
    setTabs((prev) =>
      prev.map((tab) => (tab.documentKey === documentKey ? { ...tab, content } : tab)),
    );
  }

  async function saveActiveFile() {
    if (!activeTabKey) {
      addOutputEntry("warn", "save skipped: no active tab");
      return;
    }
    const docModel = modelRegistry.get(activeTabKey);
    if (!docModel) {
      addOutputEntry("warn", "save skipped: no model for the active tab");
      return;
    }
    const tab = tabs.find((entry) => entry.documentKey === activeTabKey);
    if (!tab) {
      addOutputEntry("warn", "save skipped: tab state missing");
      return;
    }
    const content = docModel.model.getValue();
    setBusy(true);
    try {
      // Encoding-aware save: re-encode with the document's own encoding. An
      // unrepresentable character refuses the save instead of being replaced.
      const encoded = encodeText(content, tab.encoding);
      if (encoded.unrepresentable.length > 0) {
        setError(
          `Save refused: ${encoded.unrepresentable.map((character) => `U+${character.codePointAt(0)!.toString(16)}`).join(", ")} cannot be represented in ${tab.encoding}. Keep the file in UTF-8 or remove the characters.`,
        );
        addOutputEntry("error", `Save refused (unrepresentable characters for ${tab.encoding}).`);
        return;
      }
      if (tab.lineEnding === "mixed") {
        setError(
          "Save refused: this file has mixed line endings. Open it as UTF-8 and normalize the endings explicitly to preserve the original bytes.",
        );
        addOutputEntry("error", "Save refused (mixed line endings are preserved read-only).");
        return;
      }
      await adapter.saveDocument(docModel.relativePath, encoded.bytes);
      modelRegistry.markSaved(activeTabKey, content);
      setTabs((prev) =>
        prev.map((entry) => (entry.documentKey === activeTabKey ? { ...entry, dirty: false, content } : entry)),
      );
      // The content is now on disk: the recovery buffer is redundant.
      if (!(adapter instanceof MockWorkbenchAdapter)) {
        void adapter.discardRecovery(activeTabKey.slice(0, 64)).catch(() => undefined);
      }
      addOutputEntry("info", `Saved ${docModel.relativePath} (${tab.encoding}).`);
    } catch (error) {
      const message = String(error);
      setError(message);
      addOutputEntry("error", `Save failed: ${message.slice(0, 160)}`);
      if (message.includes("changed on disk")) {
        // Open the actionable conflict view with the fresh disk content.
        try {
          const read = await adapter.readDocument(docModel.relativePath);
          const disk = decodeBytes(read.bytes, tab.encoding);
          setConflict({
            relativePath: docModel.relativePath,
            editorContent: content,
            diskContent: disk.text,
            diskRevision: read.revision,
            reason: "The document changed on disk since your last read. Your unsaved content is on the left; the disk version is on the right.",
          });
        } catch {
          // The document disappeared; the redacted alert above is the report.
        }
      }
    } finally {
      setBusy(false);
    }
  }

  // Ctrl+S / Cmd+S saves the active document; Ctrl+Shift+P opens the palette.
  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if ((event.ctrlKey || event.metaKey) && event.key === "\\") {
        event.preventDefault();
        splitEditor("row");
        return;
      }
      if ((event.ctrlKey || event.metaKey) && event.shiftKey && event.key.toLowerCase() === "p") {
        event.preventDefault();
        setPalette({ open: true, query: "", index: 0 });
        return;
      }
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
        event.preventDefault();
        void saveActiveFile();
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  async function changeTheme(theme: Theme) {
    setBusy(true);
    setError("");
    try {
      await saveSettings({ ...settings, theme });
      setSettings({ ...settings, theme });
    } catch {
      setError("Settings could not be saved.");
    } finally {
      setBusy(false);
    }
  }

  async function toggleMock() {
    setBusy(true);
    setError("");
    try {
      if (session) {
        await endMock();
        setSession(undefined);
      } else {
        setSession(await startMock());
      }
    } catch {
      setSession(undefined);
      setError("The mock bridge could not complete the request. Check the local bridge build.");
    } finally {
      setBusy(false);
    }
  }

  function startSidebarResize(event: React.PointerEvent) {
    event.preventDefault();
    const startX = event.clientX;
    const startWidth = sidebarWidth;
    const move = (ev: PointerEvent) =>
      setSidebarWidth(Math.min(480, Math.max(160, startWidth + ev.clientX - startX)));
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }

  function startPanelResize(event: React.PointerEvent) {
    event.preventDefault();
    const startY = event.clientY;
    const startHeight = panelHeight;
    const move = (ev: PointerEvent) =>
      setPanelHeight(Math.min(480, Math.max(96, startHeight + startY - ev.clientY)));
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }

  function toggleDir(dir: string) {
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(dir)) next.delete(dir);
      else next.add(dir);
      return next;
    });
    // Expanding always reloads the directory so externally created files appear.
    void loadChildren(dir);
  }

  function renderTree(dir: string, depth: number): React.ReactNode {
    const entries = tree[dir];
    if (!entries) return <li className="tree-loading" style={{ paddingLeft: depth * 12 + 8 }}>Loading…</li>;
    return entries.map((entry) => (
      <li key={entry.relativePath} style={{ paddingLeft: depth * 12 }}>
        {entry.isDirectory ? (
          <>
            <button
              className="tree-dir"
              aria-expanded={expanded.has(entry.relativePath)}
              onClick={() => toggleDir(entry.relativePath)}
            >
              {expanded.has(entry.relativePath) ? "▾" : "▸"} 📁 {entry.relativePath.split("/").pop()}
            </button>
            {expanded.has(entry.relativePath) && (
              <ul role="group">{renderTree(entry.relativePath, depth + 1)}</ul>
            )}
          </>
        ) : (
          <button
            className="tree-file"
            onClick={() => void openFile(entry.relativePath)}
            onContextMenu={(event) => {
              event.preventDefault();
              setContextMenu({
                kind: "explorer",
                relativePath: entry.relativePath,
                documentKey: entry.relativePath.toLowerCase(),
                x: event.clientX,
                y: event.clientY,
              });
            }}
          >
            📄 {entry.relativePath.split("/").pop()}
          </button>
        )}
      </li>
    ));
  }

  return (
    <div
      className="workbench"
      style={{ "--sidebar-w": `${sidebarWidth}px`, "--panel-h": `${panelHeight}px` } as React.CSSProperties}
    >
      <header>
        <span className="mark" aria-hidden="true">M</span> MacroVix Studio
        <span className="header-project">{projectName ?? "No project"}</span>
        <WorkspaceAccess />
        <button className="header-btn" onClick={() => setPalette({ open: true, query: "", index: 0 })} title="Ctrl+Shift+P">Commands</button>
        <button className="header-btn" onClick={() => void createProject()} disabled={busy}>New Project</button>
      </header>
      <nav className="menubar" aria-label="Application menu">
        {["File", "Edit", "View"].map((category) => (
          <div key={category} className="menu-root">
            <button
              aria-haspopup="menu"
              aria-expanded={applicationMenu === category}
              onClick={() => setApplicationMenu(applicationMenu === category ? undefined : category)}
            >
              {category}
            </button>
            {applicationMenu === category && (
              <div className="menu-dropdown" role="menu" aria-label={`${category} menu`}>
                {commandsForMenu("application")
                  .filter((command) => command.category === category)
                  .map((command) => (
                    <button
                      key={command.id}
                      role="menuitem"
                      disabled={!command.enabled(registryActions)}
                      onClick={() => {
                        setApplicationMenu(undefined);
                        void command.execute(registryActions);
                      }}
                    >
                      {command.title}
                      {command.shortcut && <span className="menu-shortcut">{command.shortcut}</span>}
                    </button>
                  ))}
              </div>
            )}
          </div>
        ))}
      </nav>
      <nav className="activity-bar" aria-label="Activity">
        <button aria-label="Explorer" title="Explorer" aria-current={view === "explorer" ? "page" : undefined} onClick={() => setView("explorer")}>📁</button>
        <button aria-label="Search" title="Search" aria-current={view === "search" ? "page" : undefined} onClick={() => setView("search")}>🔍</button>
        <button aria-label="Symbols" title="Workspace symbols" aria-current={view === "symbols" ? "page" : undefined} onClick={() => setView("symbols")}>ƒ</button>
        <button aria-label="API Browser" title="API Browser and static inspector" aria-current={view === "api" ? "page" : undefined} onClick={() => setView("api")}>API</button>
        <button aria-label="Forms" title="Visual Form Designer" aria-current={view === "forms" ? "page" : undefined} onClick={() => setView("forms")}>Form</button>
        <button aria-label="Workflows" title="Visual Workflow Designer" aria-current={view === "workflows" ? "page" : undefined} onClick={() => setView("workflows")}>Flow</button>
        <button aria-label="Run" title="Run, Batch & Debug (Mock / Offline)" aria-current={view === "execution" ? "page" : undefined} onClick={() => setView("execution")}>Run</button>
        <button aria-label="Git" title="Read-only Git inspection" aria-current={view === "git" ? "page" : undefined} onClick={() => setView("git")}>Git</button>
        <button aria-label="AI" title="AI assistant" aria-current={view === "ai" ? "page" : undefined} onClick={() => setView("ai")}>AI</button>
        <button aria-label="Recovery" title="Recovery" aria-current={view === "recovery" ? "page" : undefined} onClick={() => setView("recovery")}>⚑</button>
        <button aria-label="Settings" title="Settings" aria-current={view === "settings" ? "page" : undefined} onClick={() => setView("settings")}>⚙</button>
        <button aria-label="Welcome" title="Welcome" aria-current={view === "welcome" ? "page" : undefined} onClick={() => setView("welcome")}>⌂</button>
      </nav>
      <aside className="sidebar" aria-label="Sidebar">
        <div className="sidebar-resizer" role="separator" aria-orientation="vertical"
          aria-label="Resize sidebar" onPointerDown={startSidebarResize} />
        {view === "explorer" && (
          <div className="sidebar-section">
            <h3>Project Explorer</h3>
            {projectName ? (
              <>
                <div className="explorer-actions">
                  <input
                    ref={newFileInputRef}
                    aria-label="New file name"
                    placeholder="Name.bas"
                    value={newFileName}
                    onChange={(event) => setNewFileName(event.currentTarget.value)}
                    onKeyDown={(event) => { if (event.key === "Enter") void createFile(); }}
                  />
                  <button onClick={() => void createFile()} disabled={busy || !newFileName.trim()}>New File</button>
                </div>
                <ul aria-label="Project files">{renderTree("", 0)}</ul>
              </>
            ) : (
              <p>No project open.</p>
            )}
          </div>
        )}
        {view === "search" && (
          <div className="sidebar-section">
            <h3>Search</h3>
            <div className="explorer-actions">
              <input
                aria-label="Search pattern"
                placeholder="Search the workspace"
                value={searchPattern}
                onChange={(event) => setSearchPattern(event.currentTarget.value)}
                onKeyDown={(event) => { if (event.key === "Enter") void runSearch(); }}
              />
              <button onClick={() => void runSearch()} disabled={busy || !searchPattern}>Search</button>
            </div>
            <ul aria-label="Search results">
              {searchResults.map((result) => (
                <li key={`${result.relativePath}:${result.line}`}>
                  <button className="tree-file" onClick={() => void openFile(result.relativePath)}>
                    {result.relativePath}:{result.line} — {result.text.slice(0, 60)}
                  </button>
                </li>
              ))}
              {searchResults.length === 0 && searchPattern.length > 0 && !busy && (
                <li>No matches.</li>
              )}
            </ul>
            <div className="explorer-actions">
              <input
                aria-label="Replacement text"
                placeholder="Replace with…"
                value={replacePattern}
                onChange={(event) => setReplacePattern(event.currentTarget.value)}
              />
              <button
                onClick={() => void runReplacement()}
                disabled={busy || !searchPattern || searchResults.length === 0}
              >
                Replace All…
              </button>
            </div>
            {replacementProgress && (
              <p aria-label="Replacement result">{replacementProgress}</p>
            )}
          </div>
        )}
        {view === "symbols" && (
          <div className="sidebar-section">
            <h3>Workspace symbols</h3>
            <div className="explorer-actions">
              <input
                aria-label="Symbol query"
                placeholder="Symbol prefix…"
                value={symbolQuery}
                onChange={(event) => setSymbolQuery(event.currentTarget.value)}
                onKeyDown={(event) => { if (event.key === "Enter") void runSymbolSearch(); }}
              />
              <button
                onClick={() => void runSymbolSearch()}
                disabled={busy || adapter instanceof MockWorkbenchAdapter}
              >
                Find
              </button>
            </div>
            <ul aria-label="Workspace symbols">
              {symbolResults.map((symbol) => (
                <li key={`${symbol.modulePath}:${symbol.name}:${symbol.line}`}>
                  <button
                    className="tree-file"
                    title={symbol.detail}
                    onClick={() => void jumpToSymbol(symbol.modulePath, symbol.line)}
                  >
                    {symbol.kind} {symbol.name} — {symbol.modulePath}:{symbol.line}
                  </button>
                  <button
                    aria-label={`Analyze rename candidates for ${symbol.name}`}
                    onClick={() => void runRenameImpact(symbol)}
                    disabled={renameImpactBusy || symbolGeneration === undefined || adapter instanceof MockWorkbenchAdapter}
                  >
                    Analyze rename impact
                  </button>
                </li>
              ))}
              {symbolResults.length === 0 && (
                <li>No symbols yet.</li>
              )}
            </ul>
            {renameImpactBusy && <p role="status">Analyzing rename impact…</p>}
            {renameImpact && (
              <section aria-label="Rename impact report">
                <h4>Rename impact · {renameImpact.status}</h4>
                <p>{renameImpact.analysisNote}</p>
                {renameImpact.status === "available" && (
                  <>
                    <p>{renameImpact.candidateSites.length} lexical candidate(s){renameImpact.truncated ? " · truncated" : ""}</p>
                    <ul aria-label="Rename candidate sites">
                      {renameImpact.candidateSites.map((site, index) => (
                        <li key={`${site.relativePath}:${site.line}:${site.column}:${index}`}>
                          {site.relativePath}:{site.line}:{site.column}
                        </li>
                      ))}
                    </ul>
                  </>
                )}
              </section>
            )}
          </div>
        )}
        {view === "api" && <ApiBrowserPanel state={metadataState} />}
        {view === "ai" && (
          <AiPanel
            key={aiProjectId}
            controller={aiController}
            DiffView={DiffView}
            hasUnsavedChanges={(path) =>
              tabs.some((tab) => tab.dirty && tab.relativePath.toLowerCase() === path.toLowerCase())}
            projectId={aiProjectId}
            openFile={activeTab?.relativePath}
          />
        )}
        {view === "forms" && (
          <FormDesignerPanel
            projectId={adapter instanceof ProductionWorkbenchAdapter ? adapter.currentProjectId : undefined}
            onSaveJson={async (relativePath, content) => {
              await adapter.saveDocument(relativePath, new TextEncoder().encode(content));
              addOutputEntry("info", `Saved form IR to ${relativePath}.`);
            }}
          />
        )}
        {view === "workflows" && (
          <WorkflowDesignerPanel
            projectId={adapter instanceof ProductionWorkbenchAdapter ? adapter.currentProjectId : undefined}
            onSaveJson={async (relativePath, content) => {
              await adapter.saveDocument(relativePath, new TextEncoder().encode(content));
              addOutputEntry("info", `Saved workflow IR to ${relativePath}.`);
            }}
          />
        )}
        {view === "execution" && (
          <ExecutionPanel
            projectId={adapter instanceof ProductionWorkbenchAdapter ? adapter.currentProjectId : undefined}
            onNavigateSource={(sourcePath, line) => {
              if (sourcePath) {
                void openFile(sourcePath).then(() => {
                  addOutputEntry("info", `Navigated to ${sourcePath}:${line}`);
                });
              }
            }}
          />
        )}
        {view === "git" && (
          <GitInspectionPanel
            adapter={adapter instanceof ProductionWorkbenchAdapter ? adapter : undefined}
            projectId={adapter instanceof ProductionWorkbenchAdapter ? adapter.currentProjectId : undefined}
          />
        )}
        {view === "settings" && (
          <div className="sidebar-section">
            <h3>Settings</h3>
            <label>Theme
              <select value={settings.theme} disabled={busy}
                onChange={(event) => void changeTheme(event.currentTarget.value as Theme)}>
                <option value="system">System</option>
                <option value="light">Light</option>
                <option value="dark">Dark</option>
              </select>
            </label>
          </div>
        )}
        {view === "recovery" && (
          <div className="sidebar-section">
            <h3>Recovery</h3>
            <button onClick={() => void loadRecovery()} disabled={busy || adapter instanceof MockWorkbenchAdapter}>
              Load recovery state
            </button>
            <ul aria-label="Recovery buffers">
              {recoveryEntries.map((entry) => (
                <li key={entry.bufferId} className="recovery-entry">
                  <strong>{entry.relativePath}</strong>
                  <span> · saved {entry.savedUtc}</span>
                  <span> · {entry.encoding}{entry.encoding === "utf-8-bom" ? " (BOM)" : ""} · {entry.lineEnding}</span>
                  <span>
                    {" "}· {entry.diskChanged === null
                      ? "document no longer on disk"
                      : entry.diskChanged
                        ? "disk version changed"
                        : "disk version unchanged"}
                  </span>
                  <div className="recovery-actions">
                    <button
                      onClick={() =>
                        void restoreRecovery(
                          entry.bufferId,
                          entry.relativePath,
                          entry.content,
                          (entry.encoding ?? "utf-8") as EncodingKind,
                          (entry.lineEnding ?? "lf") as LineEndingKind,
                        )
                      }
                    >
                      Restore as unsaved
                    </button>
                    <button
                      onClick={() => {
                        void (async () => {
                          try {
                            const read = await adapter.readDocument(entry.relativePath);
                            const disk = decodeBytes(read.bytes, "utf-8");
                            setConflict({
                              relativePath: entry.relativePath,
                              editorContent: entry.content,
                              diskContent: disk.text,
                              diskRevision: read.revision,
                              reason: `Recovery comparison (recovered ${entry.savedUtc}).`,
                            });
                          } catch {
                            setConflict({
                              relativePath: entry.relativePath,
                              editorContent: entry.content,
                              diskContent: "",
                              diskRevision: "",
                              reason: "Recovery comparison: the document no longer exists on disk.",
                            });
                          }
                        })();
                      }}
                    >
                      Compare
                    </button>
                    <button onClick={() => void discardRecovery(entry.bufferId, entry.relativePath)}>
                      Discard…
                    </button>
                  </div>
                </li>
              ))}
              {recoveryEntries.length === 0 && <li>No recovery buffers loaded.</li>}
            </ul>
          </div>
        )}
        {view === "welcome" && (
          <div className="sidebar-section">
            <h3>Welcome</h3>
            <p>Studio works offline. Use the mock bridge to preview a simulated session.</p>
            <button disabled={busy} onClick={() => void toggleMock()}>
              {session ? "Disconnect mock" : "Connect mock"}
            </button>
            <h4>Native status</h4>
            <p aria-label="Connection state">
              <strong>{(() => {
                const status = nativeStatus(false, session ? { generation: session.session.generation } : undefined);
                return status.state;
              })()}</strong>
              {" — "}{(() => {
                const status = nativeStatus(false, session ? { generation: session.session.generation } : undefined);
                return status.detail;
              })()}
            </p>
            {session ? (
              <>
                <h5>Simulated capability report (not native evidence)</h5>
                <ul aria-label="Simulated capabilities">{session.capabilities.map((item) =>
                  <li key={item.name}><strong>{item.name}</strong> · {item.status} — {item.evidence}</li>
                )}</ul>
              </>
            ) : (
              <p>No bridge session. Native CorelDRAW connection is unavailable in this build.</p>
            )}
            <h5>Recorded qualification evidence</h5>
            <p aria-label="Recorded evidence banner">
              Recorded evidence — <strong>not a live CorelDRAW session</strong>.
            </p>
            <p>{RECORDED_NATIVE_BASELINE.installation}</p>
            <ul aria-label="Qualified native capabilities">
              {RECORDED_NATIVE_BASELINE.capabilities.map((capability) => (
                <li key={capability.operation}>
                  <strong>{capability.operation}</strong> · {capability.status} ({capability.provenance})
                </li>
              ))}
            </ul>
          </div>
        )}
      </aside>
      <main className="editor-area">
        {error && <p role="alert">{error}</p>}
        <div
          className={`groups-container ${groups.length > 1 ? (groupDirection === "column" ? "groups-column" : "groups-row") : ""}`}
        >
          {groups.map((group, index) => (
            <div
              key={group.id}
              className={`editor-group ${group.id === activeGroupId ? "active-group" : ""}`}
              data-debug-group={group.id}
              data-debug-tabkeys={group.tabKeys.join("|")}
              style={{ flexBasis: groups.length > 1 ? `${groupFlex[group.id] ?? 100 / groups.length}%` : "100%" }}
              onPointerDown={() => setActiveGroupId(group.id)}
            >
              <div className="tab-strip" role="tablist" aria-label={`Open documents (group ${index + 1})`}>
                {group.tabKeys.map((key) => {
                  const tab = tabs.find((entry) => entry.documentKey === key);
                  if (!tab) return null;
                  return (
                    <div key={key} role="tab" aria-selected={group.activeTabKey === key}
                      tabIndex={0}
                      className={`tab ${group.activeTabKey === key ? "active" : ""}`}
                      onClick={() => activateTab(group.id, key)}
                      onContextMenu={(event) => {
                        event.preventDefault();
                        setContextMenu({
                          kind: "tab",
                          relativePath: tab.relativePath,
                          documentKey: key,
                          x: event.clientX,
                          y: event.clientY,
                        });
                      }}
                      onKeyDown={(event) => { if (event.key === "Enter") activateTab(group.id, key); }}>
                      {tab.dirty ? "● " : ""}{tab.relativePath}
                      <button className="tab-close" aria-label={`Close ${tab.relativePath}`}
                        onClick={(event) => { event.stopPropagation(); closeTab(key); }}>×</button>
                    </div>
                  );
                })}
              </div>
              {group.activeTabKey && tabs.some((entry) => entry.documentKey === group.activeTabKey) ? (
                <div
                  ref={(element) => {
                    if (element) monacoContainerRefs.current.set(group.id, element);
                    else monacoContainerRefs.current.delete(group.id);
                  }}
                  className="monaco-container"
                  role="tabpanel"
                  aria-label={`Editor for ${group.activeTabKey} (group ${index + 1})`}
                />
              ) : (
                <div className="editor-group-empty" aria-label={`Empty editor group ${index + 1}`}>
                  <p>Empty group — open a file or split to place an editor here.</p>
                </div>
              )}
            </div>
          ))}
        </div>
        {groups.length === 0 || tabs.length === 0 ? (
          groups.every((group) => group.tabKeys.length === 0) && (
            <div className="editor-placeholder">
              <h1>Welcome to MacroVix Studio</h1>
              <p>Create a project to start editing, or use the mock bridge to preview a simulated session.</p>
            </div>
          )
        ) : null}
      </main>
      <div className="panel-resizer" role="separator" aria-orientation="horizontal"
        aria-label="Resize output panel" onPointerDown={startPanelResize} />
      <div className="bottom-panel" aria-label="Output">
        <h4>Output</h4>
        <ul aria-label="Output log">
          {outputEntries.map((entry, index) => (
            <li key={index} className={`output-${entry.kind}`}>
              [{new Date(entry.timestamp).toLocaleTimeString([], { hourCycle: "h23" })}] {entry.message}
            </li>
          ))}
          {outputEntries.length === 0 && <li>No output yet.</li>}
        </ul>
      </div>
      <footer role="status">
        {busy ? "Working…" : bridgeLabel(session)} · Native unavailable
        {activeTab && (
          <span>
            {" "}· {activeTab.relativePath}
            {modelRegistry.isDirty(activeTabKey!) ? " ●" : ""}
            {" · "}
            <select
              aria-label="Document encoding"
              value={activeTab.encoding}
              onChange={(event) => {
                const next = event.currentTarget.value as EncodingKind;
                if (next === activeTab.encoding) return;
                const confirmed = window.confirm(
                  `Change the document encoding to ${next}? The content is re-decoded from the original bytes with ${next}; saving then writes ${next} bytes.`,
                );
                if (!confirmed) return;
                setTabs((prev) =>
                  prev.map((entry) => {
                    if (entry.documentKey !== activeTabKey) return entry;
                    // Re-decode from the original bytes so the text matches the
                    // newly selected encoding (no transcode of the already-
                    // decoded text; disk bytes are untouched until a save).
                    if (!entry.originalBytes) return { ...entry, encoding: next };
                    const reDecoded = decodeBytes(entry.originalBytes, next);
                    const model = modelRegistry.get(entry.documentKey);
                    if (model) {
                      model.model.setValue(reDecoded.text);
                      model.savedContent = reDecoded.text;
                    }
                    addOutputEntry(
                      "info",
                      `${entry.relativePath}: re-decoded with ${next}; save will write ${next} bytes.`,
                    );
                    return {
                      ...entry,
                      encoding: next,
                      content: reDecoded.text,
                      dirty: false,
                      lineEnding: lineEndingOf(reDecoded.text),
                    };
                  }),
                );
              }}
            >
              <option value="utf-8">UTF-8</option>
              <option value="utf-8-bom">UTF-8 BOM</option>
              <option value="windows-1252">Windows-1252</option>
              <option value="undetermined">Undetermined (byte-exact)</option>
            </select>
            {" · "}
            {activeTab.lineEnding}
            {activeTab.encoding === "utf-8-bom" ? " · BOM" : ""}
          </span>
        )}
      </footer>
      {conflict && (
        <div className="palette-overlay" role="presentation">
          <div className="conflict-dialog" role="dialog" aria-label="Conflict resolution">
            <h4>Conflict — {conflict.relativePath}</h4>
            <p>{conflict.reason}</p>
            <p>Left: your unsaved content · Right: current disk content (revision {conflict.diskRevision ? conflict.diskRevision.slice(0, 20) + "…" : "none"}).</p>
            <div ref={conflictDiffRef} className="conflict-diff" />
            <div className="conflict-actions">
              <button onClick={() => void resolveConflictReload(conflict)}>Reload from disk…</button>
              <button
                onClick={() => {
                  void (async () => {
                    // Save the resolved (editor-side) content with the freshly
                    // validated disk revision — full authorization, containment,
                    // encoding and revision checks apply again.
                    const encoded = encodeText(conflict.editorContent, "utf-8");
                    if (encoded.unrepresentable.length > 0) {
                      setError("Save refused: unrepresentable characters for the chosen encoding.");
                      return;
                    }
                    try {
                      await adapter.saveDocument(conflict.relativePath, encoded.bytes);
                      setConflict(undefined);
                      addOutputEntry("info", `Resolved conflict saved for ${conflict.relativePath}.`);
                    } catch (error) {
                      setError(String(error));
                    }
                  })();
                }}
              >
                Save resolved content
              </button>
              <button
                onClick={() => {
                  void (async () => {
                    const copyPath = conflict.relativePath.replace(/(\.[^.]+)?$/, (match) => `.resolved${match || ".txt"}`);
                    const encoded = encodeText(conflict.editorContent, "utf-8");
                    try {
                      await adapter.saveDocument(copyPath, encoded.bytes);
                      setConflict(undefined);
                      await loadChildren("");
                      addOutputEntry("info", `Editor content saved as a separate file: ${copyPath}.`);
                    } catch (error) {
                      setError(String(error));
                    }
                  })();
                }}
              >
                Save as separate file
              </button>
              <button onClick={() => { setConflict(undefined); editorRefs.current.get(activeGroupId)?.focus(); }}>Keep editing</button>
            </div>
          </div>
        </div>
      )}
      {palette.open && (
        <div className="palette-overlay" role="presentation"
          onClick={() => { setPalette({ open: false, query: "", index: 0 }); editorRefs.current.get(activeGroupId)?.focus(); }}>
          <div className="palette" role="dialog" aria-label="Command palette"
            onClick={(event) => event.stopPropagation()}>
            <input
              autoFocus
              aria-label="Command search"
              placeholder="Type a command…"
              value={palette.query}
              onChange={(event) => setPalette({ ...palette, query: event.currentTarget.value, index: 0 })}
              onKeyDown={(event) => {
                const results = searchCommands(palette.query);
                if (event.key === "Escape") {
                  setPalette({ open: false, query: "", index: 0 });
                  editorRefs.current.get(activeGroupId)?.focus();
                  return;
                }
                if (event.key === "ArrowDown") {
                  event.preventDefault();
                  setPalette({ ...palette, index: Math.min(results.length - 1, palette.index + 1) });
                  return;
                }
                if (event.key === "ArrowUp") {
                  event.preventDefault();
                  setPalette({ ...palette, index: Math.max(0, palette.index - 1) });
                  return;
                }
                if (event.key === "Enter") {
                  const command = results[palette.index];
                  if (!command) return;
                  setPalette({ open: false, query: "", index: 0 });
                  if (!command.enabled(registryActions)) {
                    addOutputEntry("warn", `${command.title} is not available right now.`);
                    return;
                  }
                  void command.execute(registryActions);
                }
              }}
            />
            <ul aria-label="Command results">
              {searchCommands(palette.query).map((command, index) => (
                <li key={command.id}>
                  <button
                    className={index === palette.index ? "palette-item active" : "palette-item"}
                    aria-current={index === palette.index}
                    disabled={!command.enabled(registryActions)}
                    onMouseEnter={() => setPalette({ ...palette, index })}
                    onClick={() => {
                      setPalette({ open: false, query: "", index: 0 });
                      void command.execute(registryActions);
                    }}
                  >
                    <span>{command.category}: {command.title}</span>
                    {command.shortcut && <span className="menu-shortcut">{command.shortcut}</span>}
                  </button>
                </li>
              ))}
              {searchCommands(palette.query).length === 0 && <li>No matching commands.</li>}
            </ul>
          </div>
        </div>
      )}
      {contextMenu && (
        <div className="context-overlay" role="presentation" onClick={() => setContextMenu(undefined)}
          onContextMenu={(event) => { event.preventDefault(); setContextMenu(undefined); }}>
          <div className="menu-dropdown context-menu" role="menu"
            aria-label={`${contextMenu.kind} context menu`}
            style={{ left: contextMenu.x, top: contextMenu.y }}
            onClick={(event) => event.stopPropagation()}>
            {commandsForMenu(contextMenu.kind === "explorer" ? "explorerContext" : "tabContext").map((command) => (
              <button
                key={command.id}
                role="menuitem"
                disabled={!command.enabled(registryActions)}
                onClick={() => {
                  setContextMenu(undefined);
                  void command.execute(registryActions, contextMenu.documentKey);
                }}
              >
                {command.title}
              </button>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}

const root = document.getElementById("root");
if (!root) throw new Error("Workbench root is missing.");
createRoot(root).render(<StrictMode><Workbench /></StrictMode>);
