import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, test } from "vitest";
import { AiPanel } from "./AiPanel";
import { AiController, type AiClient, type AiStep } from "./model";

const token = `mvxrev-${"0".repeat(64)}`;
const context: AiStep = {
  kind: "context",
  preview: {
    digest: "d1",
    pack: {
      contextPackId: "c1", sessionId: "s1", totalBytes: 5, requiresConsent: true, truncated: true,
      items: [{ sourcePath: "src/a.bas", provenance: "projectFile", redacted: true, byteCount: 5 }],
    },
    entries: [{
      item: { sourcePath: "src/a.bas", provenance: "projectFile", redacted: true, byteCount: 5 },
      content: "<b>x</b>",
    }],
  },
};
const tool: AiStep = {
  kind: "tool",
  call: { toolCallId: "t1", sessionId: "s1", name: "readSearch", status: "pendingApproval", detail: "" },
  arguments: "{\"q\":\"Sub\"}",
};
const diff: AiStep = {
  kind: "diff",
  review: {
    digest: "d2", before: "a", after: "b",
    proposal: {
      proposalId: "p1", sessionId: "s1", targetPath: "src/a.bas", baseRevisionToken: token,
      hunks: [{ startLine: 1, lineCount: 1, replacement: "b" }], summary: "Rename", status: "proposed",
    },
  },
};
const done: AiStep = { kind: "done", text: "finished" };

/** Stands in for the backend, which does not exist until T6-08. */
function fake(steps: AiStep[]) {
  const calls: string[] = [];
  const next = async () => steps.shift() ?? done;
  const client: AiClient = {
    start: async () => { calls.push("start"); return next(); },
    decideContext: async (digest, decision) => { calls.push(`context ${digest} ${decision}`); return next(); },
    decideTool: async (id, decision) => { calls.push(`tool ${id} ${decision}`); return next(); },
    decideProposal: async (id, digest, decision) => { calls.push(`proposal ${id} ${digest} ${decision}`); },
    applyProposal: async (id) => { calls.push(`apply ${id}`); return next(); },
    cancel: async () => { calls.push("cancel"); },
  };
  return { calls, controller: new AiController(client) };
}

const markup = (controller: AiController, unsaved = false) =>
  renderToStaticMarkup(
    <AiPanel controller={controller} DiffView={() => <div>diff</div>} hasUnsavedChanges={() => unsaved} />,
  );

describe("AI controller", () => {
  test("is unavailable and does nothing without a client", async () => {
    const controller = new AiController(undefined);
    await controller.start("ask", "hello");
    await controller.cancel();
    expect(controller.getState().phase).toBe("unavailable");
    expect(markup(controller)).toMatch(/not available/);
  });

  test("walks consent, tool, review and a separate apply", async () => {
    const { calls, controller } = fake([context, tool, diff, done]);
    await controller.start("agent", "go");
    await controller.apply();
    await controller.decideContext("approved");
    await controller.decideTool("approved");
    await controller.apply();
    expect(calls).not.toContain("apply p1");
    await controller.decideProposal("approved");
    expect(controller.getState()).toMatchObject({ phase: "diff", approved: true });
    expect(calls).not.toContain("apply p1");
    await controller.apply();
    expect(controller.getState()).toEqual({ phase: "done", text: "finished" });
    expect(calls).toEqual([
      "start", "context d1 approved", "tool t1 approved", "proposal p1 d2 approved", "apply p1",
    ]);
  });

  test("rejecting sends the rejection and says nothing happened", async () => {
    const first = fake([context]);
    await first.controller.start("ask", "go");
    await first.controller.decideContext("rejected");
    expect(first.controller.getState()).toEqual({ phase: "idle", notice: "Nothing was sent." });
    expect(first.calls).toContain("context d1 rejected");

    const second = fake([diff]);
    await second.controller.start("edit", "go");
    await second.controller.decideProposal("rejected");
    await second.controller.apply();
    expect(second.calls).toEqual(["start", "proposal p1 d2 rejected"]);
  });

  test("ignores a late answer after cancel, blank requests and invalid responses", async () => {
    const late = fake([context]);
    const pending = late.controller.start("ask", "go");
    await late.controller.cancel();
    await pending;
    expect(late.controller.getState()).toEqual({ phase: "idle", notice: "Cancelled." });

    await late.controller.start("ask", "   ");
    await late.controller.start("ask", "é".repeat(8193));
    expect(late.calls.filter((call) => call === "start")).toHaveLength(1);

    const bad = fake([{ ...tool, call: { ...tool.call, name: "x".repeat(10), extra: true } } as AiStep]);
    await bad.controller.start("ask", "go");
    expect(bad.controller.getState()).toMatchObject({ phase: "error" });
  });
});

describe("AI panel", () => {
  test("shows the outbound content escaped, with provenance and truncation", async () => {
    const { controller } = fake([context]);
    await controller.start("ask", "please");
    const html = markup(controller);
    expect(html).toContain("src/a.bas");
    expect(html).toContain("projectFile");
    expect(html).toContain("redacted");
    expect(html).toContain("cut off");
    expect(html).toContain("&lt;b&gt;x&lt;/b&gt;");
    expect(html).toContain("please");
  });

  test("shows tool arguments and blocks a proposal over unsaved edits", async () => {
    const first = fake([tool]);
    await first.controller.start("agent", "go");
    expect(markup(first.controller)).toContain("Sub");

    const second = fake([diff]);
    await second.controller.start("edit", "go");
    expect(markup(second.controller, true)).toMatch(/disabled=""[^>]*>Approve/);
    expect(markup(second.controller)).toMatch(/<button>Approve/);
  });
});
