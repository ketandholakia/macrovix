import { StrictMode, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { bridgeLabel, endMock, loadSettings, saveSettings, startMock, type MockSession, type Settings, type Theme } from "./bridge";
import "./styles.css";

function Studio() {
  const [page, setPage] = useState<"welcome" | "settings">("welcome");
  const [settings, setSettings] = useState<Settings>({ theme: "system", bridgeMode: "offline" });
  const [session, setSession] = useState<MockSession>();
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState("");

  useEffect(() => {
    let active = true;
    loadSettings()
      .then((value) => { if (active) setSettings(value); })
      .catch(() => { if (active) setError("Settings could not be loaded."); })
      .finally(() => { if (active) setBusy(false); });
    return () => { active = false; };
  }, []);

  useEffect(() => { document.documentElement.dataset.theme = settings.theme; }, [settings.theme]);

  async function changeTheme(theme: Theme) {
    const next = { ...settings, theme };
    setBusy(true);
    setError("");
    try {
      await saveSettings(next);
      setSettings(next);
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

  return <div className="workbench">
    <header><span className="mark" aria-hidden="true">M</span> MacroVix Studio</header>
    <nav aria-label="Workbench">
      <button aria-current={page === "welcome" ? "page" : undefined} onClick={() => setPage("welcome")}>Welcome</button>
      <button aria-current={page === "settings" ? "page" : undefined} onClick={() => setPage("settings")}>Settings</button>
    </nav>
    <main>
      {error && <p role="alert">{error}</p>}
      {page === "welcome" ? <section aria-labelledby="welcome-heading">
        <h1 id="welcome-heading">Welcome to MacroVix</h1>
        <p>Studio works offline. Use the mock bridge to preview a simulated session without CorelDRAW.</p>
        <button disabled={busy} onClick={() => void toggleMock()}>{session ? "Disconnect mock" : "Connect mock"}</button>
        <h2>Capability diagnostics</h2>
        {session ? <ul>{session.capabilities.map((item) =>
          <li key={item.name}><strong>{item.name}</strong> · {item.status} — {item.evidence}</li>
        )}</ul> : <p>No bridge session. Native CorelDRAW connection is unavailable in this build.</p>}
      </section> : <section aria-labelledby="settings-heading">
        <h1 id="settings-heading">Settings</h1>
        <label>Theme <select value={settings.theme} disabled={busy}
          onChange={(event) => void changeTheme(event.currentTarget.value as Theme)}>
          <option value="system">System</option><option value="light">Light</option><option value="dark">Dark</option>
        </select></label>
      </section>}
    </main>
    <footer role="status">{busy ? "Working…" : bridgeLabel(session)} · Native unavailable</footer>
  </div>;
}

const root = document.getElementById("root");
if (!root) throw new Error("Workbench root is missing.");
createRoot(root).render(<StrictMode><Studio /></StrictMode>);
