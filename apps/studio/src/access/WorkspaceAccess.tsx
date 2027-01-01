// Shows and changes workspace trust and write access. Rust owns the decision:
// granting is confirmed in a Windows box this page cannot answer.
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
import { isWorkspaceAccess, type WorkspaceAccess as Access } from "../../../../packages/protocol/src/workbench.generated";

export interface AccessViewProps {
  readonly access: Access | undefined;
  readonly busy: boolean;
  readonly error: string | undefined;
  readonly now: number;
  readonly onGrant: (hours: number) => void;
  readonly onRevoke: () => void;
}

export function accessLabel(access: Access, now: number): string {
  if (!access.trusted) return "Restricted: files cannot be changed";
  if (access.writeExpiresAt * 1000 <= now) return "Trusted, write access ended";
  const until = new Date(access.writeExpiresAt * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return `Write access until ${until}`;
}

export function AccessView({ access, busy, error, now, onGrant, onRevoke }: AccessViewProps) {
  const [hours, setHours] = useState(8);
  return (
    <span className="workspace-access">
      {error && <span role="alert">{error}</span>}
      <span>{access ? accessLabel(access, now) : error ? "" : "Checking access…"}</span>
      {access && (
        <>
          <select aria-label="Write access duration" value={hours} onChange={(event) => setHours(Number(event.currentTarget.value))}>
            <option value={1}>1 hour</option>
            <option value={8}>8 hours</option>
          </select>
          <button className="header-btn" disabled={busy} onClick={() => onGrant(hours)}>Allow writing</button>
          {access.trusted && (
            <button className="header-btn" disabled={busy} onClick={onRevoke}>Revoke access</button>
          )}
        </>
      )}
    </span>
  );
}

type Send = (command: string, payload?: { args: object }) => Promise<unknown>;

export async function readAccess(send: Send, command: string, args?: object): Promise<Access> {
  const value = await send(command, args && { args });
  if (!isWorkspaceAccess(value)) throw new Error("The access state is invalid.");
  return value;
}

export function WorkspaceAccess({ send = invoke }: { send?: Send }) {
  const [access, setAccess] = useState<Access>();
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [now, setNow] = useState(() => Date.now());

  const run = useCallback(
    async (command: string, args?: object) => {
      setBusy(true);
      setError(undefined);
      try {
        setAccess(await readAccess(send, command, args));
      } catch (failure) {
        setError(typeof failure === "string" ? failure : "Workspace access is unavailable.");
      } finally {
        setNow(Date.now());
        setBusy(false);
      }
    },
    [send],
  );

  useEffect(() => {
    void run("workspace_access_get");
  }, [run]);

  // Redraw when write access runs out.
  useEffect(() => {
    const left = access ? access.writeExpiresAt * 1000 - Date.now() : 0;
    if (left <= 0) return;
    const timer = window.setTimeout(() => setNow(Date.now()), left + 500);
    return () => window.clearTimeout(timer);
  }, [access]);

  return (
    <AccessView
      access={access}
      busy={busy}
      error={error}
      now={now}
      onGrant={(hours) => void run("workspace_access_grant", { hours })}
      onRevoke={() => void run("workspace_access_revoke")}
    />
  );
}
