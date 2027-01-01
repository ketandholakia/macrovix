// Which model answers. Rust validates and stores it; this only edits the fields.
import { useEffect, useState } from "react";
import type { AiModelSettings } from "../../../../packages/protocol/src/ai.generated";
import type { AiController } from "./model";

type Status = { readonly kind: "loading" | "ready" | "saving" | "saved" } | { readonly kind: "error"; readonly message: string };

const reason = (error: unknown) =>
  typeof error === "string" ? error : error instanceof Error ? error.message : "AI settings are unavailable.";

export function ModelSettings({ controller }: { controller: AiController }) {
  const [settings, setSettings] = useState<AiModelSettings>({ enabled: false, endpoint: "", model: "" });
  const [status, setStatus] = useState<Status>({ kind: "loading" });

  useEffect(() => {
    let current = true;
    controller.loadSettings()?.then(
      (loaded) => { if (current) { setSettings(loaded); setStatus({ kind: "ready" }); } },
      (error: unknown) => { if (current) setStatus({ kind: "error", message: reason(error) }); },
    );
    return () => { current = false; };
  }, [controller]);

  const edit = (change: Partial<AiModelSettings>) => {
    setSettings({ ...settings, ...change });
    setStatus({ kind: "ready" });
  };
  const busy = status.kind === "loading" || status.kind === "saving";

  return (
    <details className="ai-model">
      <summary>Local model: {status.kind === "loading" ? "loading…" : settings.enabled ? "on" : "off"}</summary>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          setStatus({ kind: "saving" });
          controller.saveSettings(settings)?.then(
            () => setStatus({ kind: "saved" }),
            (error: unknown) => setStatus({ kind: "error", message: reason(error) }),
          );
        }}
      >
        <label>
          Endpoint
          <input type="text" placeholder="http://127.0.0.1:11434/v1" maxLength={256} value={settings.endpoint}
            onChange={(event) => edit({ endpoint: event.currentTarget.value.trim() })} />
        </label>
        <label>
          Model name
          <input type="text" maxLength={128} value={settings.model}
            onChange={(event) => edit({ model: event.currentTarget.value.trim() })} />
        </label>
        <label className="ai-check">
          <input type="checkbox" checked={settings.enabled} onChange={(event) => edit({ enabled: event.currentTarget.checked })} />
          Use this model
        </label>
        <p className="ai-hint">
          Only a server on this computer can be used. It may itself forward requests to a cloud service; Studio cannot tell.
        </p>
        <button type="submit" disabled={busy}>Save model settings</button>
        {status.kind === "saved" && <p role="status">Saved.</p>}
        {status.kind === "error" && <p role="alert">{status.message}</p>}
      </form>
    </details>
  );
}
