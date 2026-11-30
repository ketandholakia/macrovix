import { StrictMode, useEffect, useMemo, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import EditorWorker from "monaco-editor/editor/editor.worker?worker";
import {
  bridgeLabel, endMock, loadSettings, saveSettings, startMock,
  type ActivityView, type EditorTab, type MockSession, type OutputEntry, type Settings, type Theme,
} from "./bridge";
import { MockWorkbenchAdapter } from "./mock-adapter";
import { ProductionWorkbenchAdapter } from "./workbench-api";
import { ModelRegistry, VBA_LANGUAGE_CONFIG, VBA_MONARCH_LANGUAGE } from "./editor";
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
  const modelRegistry = useMemo(() => new ModelRegistry(), []);
  const editorRef = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);
  const monacoRef = useRef<HTMLDivElement | null>(null);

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
      addOutputEntry("info", `Project "${name}" created.`);
      setView("explorer");
    } catch {
      setError("The project could not be created.");
    } finally {
      setBusy(false);
    }
  }

  async function openFile(relativePath: string) {
    try {
      const bytes = await adapter.readDocument(relativePath);
      const content = new TextDecoder().decode(bytes);
      const key = relativePath.toLowerCase();
      modelRegistry.getOrCreate(key, relativePath, content);
      setTabs((prev) =>
        prev.some((tab) => tab.documentKey === key)
          ? prev
          : [...prev, { documentKey: key, relativePath, content, dirty: false }],
      );
      setActiveTabKey(key);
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
    return () => subscription.dispose();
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
    if (!activeTabKey) return;
    const docModel = modelRegistry.get(activeTabKey);
    if (!docModel) return;
    setBusy(true);
    try {
      const content = docModel.model.getValue();
      await adapter.saveDocument(docModel.relativePath, new TextEncoder().encode(content));
      modelRegistry.markSaved(activeTabKey, content);
      setTabs((prev) =>
        prev.map((tab) => (tab.documentKey === activeTabKey ? { ...tab, dirty: false, content } : tab)),
      );
      addOutputEntry("info", `Saved ${docModel.relativePath}.`);
    } catch {
      setError(`The file "${docModel.relativePath}" could not be saved.`);
    } finally {
      setBusy(false);
    }
  }

  // Ctrl+S / Cmd+S saves the active document.
  useEffect(() => {
    function onKey(event: KeyboardEvent) {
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
          <button className="tree-file" onClick={() => void openFile(entry.relativePath)}>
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
        <button className="header-btn" onClick={() => void createProject()} disabled={busy}>New Project</button>
      </header>
      <nav className="activity-bar" aria-label="Activity">
        <button aria-label="Explorer" title="Explorer" aria-current={view === "explorer" ? "page" : undefined} onClick={() => setView("explorer")}>📁</button>
        <button aria-label="Search" title="Search" aria-current={view === "search" ? "page" : undefined} onClick={() => setView("search")}>🔍</button>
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
              <ul aria-label="Project files">{renderTree("", 0)}</ul>
            ) : (
              <p>No project open.</p>
            )}
          </div>
        )}
        {view === "search" && (
          <div className="sidebar-section">
            <h3>Search</h3>
            <p>Search arrives with the command registry slice.</p>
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
        {view === "welcome" && (
          <div className="sidebar-section">
            <h3>Welcome</h3>
            <p>Studio works offline. Use the mock bridge to preview a simulated session.</p>
            <button disabled={busy} onClick={() => void toggleMock()}>
              {session ? "Disconnect mock" : "Connect mock"}
            </button>
            <h4>Capability diagnostics</h4>
            {session ? (
              <ul>{session.capabilities.map((item) =>
                <li key={item.name}><strong>{item.name}</strong> · {item.status} — {item.evidence}</li>
              )}</ul>
            ) : (
              <p>No bridge session. Native CorelDRAW connection is unavailable in this build.</p>
            )}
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
        {activeTabKey && (
          <span>
            {" "}· {activeTabKey}{modelRegistry.isDirty(activeTabKey) ? " ●" : ""}
          </span>
        )}
      </footer>
    </div>
  );
}

const root = document.getElementById("root");
if (!root) throw new Error("Workbench root is missing.");
createRoot(root).render(<StrictMode><Workbench /></StrictMode>);
