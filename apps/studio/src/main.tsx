import { StrictMode, useEffect, useMemo, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import EditorWorker from "monaco-editor/editor/editor.worker?worker";
import {
  bridgeLabel, decodeBytes, encodeText, endMock, loadSettings, saveSettings, startMock,
  type ActivityView, type EditorTab, type EncodingKind, type MockSession, type OutputEntry,
  type Settings, type Theme,
} from "./bridge";
import { commandsForMenu, getCommand, searchCommands, type WorkbenchActions } from "./commands";
import { MockWorkbenchAdapter } from "./mock-adapter";
import { ProductionWorkbenchAdapter, type WorkbenchLayoutState } from "./workbench-api";
import { ModelRegistry, VBA_LANGUAGE_CONFIG, VBA_MONARCH_LANGUAGE } from "./editor";
import { RECORDED_NATIVE_BASELINE, nativeStatus } from "./native-status";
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
  const [sidebarWidth, setSidebarWidth] = useState(240);
  const [panelHeight, setPanelHeight] = useState(160);
  const [outputEntries, setOutputEntries] = useState<OutputEntry[]>([]);
  const [tree, setTree] = useState<Record<string, DirEntries>>({});
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [newFileName, setNewFileName] = useState("");
  const [searchPattern, setSearchPattern] = useState("");
  const [searchResults, setSearchResults] = useState<{ relativePath: string; line: number; text: string }[]>([]);
  const modelRegistry = useMemo(() => new ModelRegistry(), []);
  const editorRef = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);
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
    { bufferId: string; relativePath: string; savedUtc: string; content: string; diskChanged: boolean | null }[]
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

  async function createProject() {
    setBusy(true);
    setError("");
    try {
      const name = "Untitled Project";
      await adapter.createProject(name);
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

  /** Bounded workspace search through the authorized read-only commands. */
  async function runSearch() {
    const pattern = searchPattern.toLowerCase();
    if (!pattern) return;
    setBusy(true);
    setError("");
    setSearchResults([]);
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
    editorRef.current?.focus();
  }

  /** Load recovery buffers and classify each against the current disk revision. */
  async function loadRecovery() {
    if (adapter instanceof MockWorkbenchAdapter || !adapter.currentProjectId) {
      setRecoveryEntries([]);
      return;
    }
    try {
      const state = await adapter.projectState(adapter.currentProjectId);
      const entries: { bufferId: string; relativePath: string; savedUtc: string; content: string; diskChanged: boolean | null }[] = [];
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
          diskChanged,
        });
      }
      setRecoveryEntries(entries);
    } catch {
      setRecoveryEntries([]);
      setError("Recovery state could not be loaded.");
    }
  }

  function restoreRecovery(bufferId: string, relativePath: string, content: string, encoding: EncodingKind) {
    const key = relativePath.toLowerCase();
    modelRegistry.getOrCreate(key, relativePath, content, "lf");
    modelRegistry.markUnsaved(key);
    setTabs((prev) =>
      prev.some((tab) => tab.documentKey === key)
        ? prev
        : [...prev, { documentKey: key, relativePath, content, dirty: true, encoding, lineEnding: "lf" }],
    );
    setActiveTabKey(key);
    addOutputEntry("info", `Restored recovery buffer for ${relativePath} as unsaved editor content.`);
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
          default:
            throw new Error(`Unknown action: ${action}`);
        }
      },
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [projectName, activeTabKey, tabs],
  );

  async function openFile(relativePath: string, forceEncoding?: EncodingKind) {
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
            }],
      );
      setActiveTabKey(key);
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

  function closeTab(documentKey: string) {
    if (modelRegistry.isDirty(documentKey)) {
      addOutputEntry("warn", `Closed "${documentKey}" with unsaved changes discarded (mock adapter).`);
    }
    modelRegistry.dispose(documentKey);
    setTabs((prev) => {
      const remaining = prev.filter((tab) => tab.documentKey !== documentKey);
      if (activeTabKey === documentKey) {
        setActiveTabKey(remaining.at(-1)?.documentKey);
      }
      return remaining;
    });
  }

  // Monaco editor mount + model attachment. The model registry owns lifetime;
  // this effect only mounts the editor widget and subscribes dirty tracking.
  useEffect(() => {
    const container = monacoRef.current;
    if (!container) return;
    const activeTab = tabs.find((tab) => tab.documentKey === activeTabKey);
    if (!activeTab) {
      editorRef.current?.dispose();
      editorRef.current = null;
      return;
    }
    const docModel = modelRegistry.getOrCreate(activeTabKey!, activeTab.relativePath, activeTab.content);
    if (!editorRef.current) {
      editorRef.current = monaco.editor.create(container, {
        model: docModel.model,
        minimap: { enabled: false },
        fontSize: 14,
        automaticLayout: true,
      });
    } else {
      editorRef.current.setModel(docModel.model);
    }
    const subscription = docModel.model.onDidChangeContent(() => {
      const dirty = modelRegistry.isDirty(activeTabKey!);
      setTabs((prev) =>
        prev.map((tab) => (tab.documentKey === activeTabKey ? { ...tab, dirty } : tab)),
      );
    });
    // Track the live cursor/selection so the session snapshot can persist it.
    const cursorSubscription = editorRef.current!.onDidChangeCursorPosition(() => {
      const position = editorRef.current!.getPosition();
      const selection = editorRef.current!.getSelection();
      if (!position) return;
      livePositionsRef.current.set(activeTabKey!, {
        line: position.lineNumber,
        column: position.column,
        ...(selection && !selection.isEmpty()
          ? { selectionLine: selection.endLineNumber, selectionColumn: selection.endColumn }
          : {}),
      });
    });
    // Apply a persisted cursor/selection once per restore.
    const persisted = positionsRef.current.get(activeTabKey!);
    if (persisted) {
      positionsRef.current.delete(activeTabKey!);
      editorRef.current!.setPosition({ lineNumber: persisted.line, column: persisted.column });
      if (persisted.selectionLine && persisted.selectionColumn) {
        editorRef.current!.setSelection({
          startLineNumber: persisted.selectionLine,
          startColumn: persisted.selectionColumn,
          endLineNumber: persisted.line,
          endColumn: persisted.column,
        });
      }
      editorRef.current!.revealLineInCenter(persisted.line);
    }
    return () => {
      subscription.dispose();
      cursorSubscription.dispose();
    };
  }, [activeTabKey, tabs, modelRegistry]);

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
    setBusy(true);
    try {
      const content = docModel.model.getValue();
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
    if (!tree[dir]) void loadChildren(dir);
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
          </div>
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
                  <span>
                    {" "}· {entry.diskChanged === null
                      ? "document no longer on disk"
                      : entry.diskChanged
                        ? "disk version changed"
                        : "disk version unchanged"}
                  </span>
                  <div className="recovery-actions">
                    <button
                      onClick={() => void restoreRecovery(entry.bufferId, entry.relativePath, entry.content, "utf-8")}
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
        <div className="tab-strip" role="tablist" aria-label="Open documents">
          {tabs.map((tab) => (
            <div key={tab.documentKey} role="tab" aria-selected={tab.documentKey === activeTabKey}
              tabIndex={0}
              className={`tab ${tab.documentKey === activeTabKey ? "active" : ""}`}
              onClick={() => setActiveTabKey(tab.documentKey)}
              onContextMenu={(event) => {
                event.preventDefault();
                setContextMenu({
                  kind: "tab",
                  relativePath: tab.relativePath,
                  documentKey: tab.documentKey,
                  x: event.clientX,
                  y: event.clientY,
                });
              }}
              onKeyDown={(event) => { if (event.key === "Enter") setActiveTabKey(tab.documentKey); }}>
              {tab.dirty ? "● " : ""}{tab.relativePath}
              <button className="tab-close" aria-label={`Close ${tab.relativePath}`}
                onClick={(event) => { event.stopPropagation(); closeTab(tab.documentKey); }}>×</button>
            </div>
          ))}
        </div>
        {activeTabKey && tabs.length > 0 ? (
          <div ref={monacoRef} className="monaco-container"
            role="tabpanel" aria-label={`Editor for ${activeTabKey}`} />
        ) : (
          <div className="editor-placeholder">
            <h1>Welcome to MacroVix Studio</h1>
            <p>Create a project to start editing, or use the mock bridge to preview a simulated session.</p>
          </div>
        )}
      </main>
      <div className="panel-resizer" role="separator" aria-orientation="horizontal"
        aria-label="Resize output panel" onPointerDown={startPanelResize} />
      <div className="bottom-panel" aria-label="Output">
        <h4>Output</h4>
        <ul aria-label="Output log">
          {outputEntries.map((entry, index) => (
            <li key={index} className={`output-${entry.kind}`}>
              [{entry.timestamp.slice(11, 19)}] {entry.message}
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
                  `Changing the encoding to ${next} changes the bytes written on save. Existing ${activeTab.encoding} bytes are not converted until you save. Continue?`,
                );
                if (!confirmed) return;
                setTabs((prev) =>
                  prev.map((entry) =>
                    entry.documentKey === activeTabKey ? { ...entry, encoding: next } : entry,
                  ),
                );
                addOutputEntry("warn", `${activeTab.relativePath}: save encoding set to ${next}.`);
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
              <button onClick={() => { setConflict(undefined); editorRef.current?.focus(); }}>Keep editing</button>
            </div>
          </div>
        </div>
      )}
      {palette.open && (
        <div className="palette-overlay" role="presentation"
          onClick={() => { setPalette({ open: false, query: "", index: 0 }); editorRef.current?.focus(); }}>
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
                  editorRef.current?.focus();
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
