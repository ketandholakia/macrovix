import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, test } from "vitest";
import { AccessView, accessLabel, readAccess } from "./WorkspaceAccess";

const now = 1_000_000_000_000;
const until = now / 1000 + 3600;

const markup = (trusted: boolean, writeExpiresAt: number, error?: string) =>
  renderToStaticMarkup(
    <AccessView access={{ trusted, writeExpiresAt }} busy={false} error={error} now={now}
      onGrant={() => undefined} onRevoke={() => undefined} />,
  );

describe("workspace access", () => {
  test("says what is allowed and offers revoking only when trusted", () => {
    expect(markup(false, 0)).toContain("Restricted");
    expect(markup(false, 0)).not.toContain("Revoke access");
    expect(markup(true, until)).toContain("Write access until");
    expect(markup(true, until)).toContain("Revoke access");
    expect(accessLabel({ trusted: true, writeExpiresAt: now / 1000 - 1 }, now)).toBe("Trusted, write access ended");
    expect(markup(false, 0, "Access was not granted.")).toContain('role="alert"');
  });

  test("sends the chosen duration and refuses a malformed answer", async () => {
    const sent: unknown[] = [];
    const send = async (command: string, payload?: { args: object }) => {
      sent.push([command, payload]);
      return command === "workspace_access_grant" ? { trusted: true, writeExpiresAt: until } : { trusted: "yes" };
    };
    await readAccess(send, "workspace_access_grant", { hours: 1 });
    expect(sent[0]).toEqual(["workspace_access_grant", { args: { hours: 1 } }]);
    await expect(readAccess(send, "workspace_access_get")).rejects.toThrow(/invalid/);
  });
});
