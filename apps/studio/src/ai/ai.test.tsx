import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, test } from "vitest";
import { AiPanel } from "./AiPanel";
import { createAiClient } from "./client";
import { AiController, type AiClient, type AiStep } from "./model";

const token = `mvxrev-${"0".repeat(64)}`;
const context: AiStep & { kind: "context" } = {
  kind: "context",
  preview: {
    digest: "d1",
    destination: "test-model at http://127.0.0.1:1234",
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
const done: AiStep = { kind: "done", text: "finished", simulated: true, model: "" };
const scope = { projectId: "prj", paths: [], includeGitDiff: false };

/** Stands in for the backend. */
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
    settings: async () => ({ enabled: false, endpoint: "", model: "" }),
    saveSettings: async (next) => next,
  };
  return { calls, controller: new AiController(client) };
}

const markup = (controller: AiController, unsaved = false) =>
  renderToStaticMarkup(
    <AiPanel
      controller={controller}
      DiffView={() => <div>diff</div>}
      hasUnsavedChanges={() => unsaved}
      projectId="prj"
      openFile="src/a.bas"
    />,
  );

describe("AI controller", () => {
  test("is unavailable and does nothing without a client", async () => {
    const controller = new AiController(undefined);
    await controller.start("ask", "hello", scope);
    await controller.cancel();
    expect(controller.getState().phase).toBe("unavailable");
    expect(markup(controller)).toMatch(/not available/);
  });

  test("walks consent, tool, review and a separate apply", async () => {
    const { calls, controller } = fake([context, tool, diff, done]);
    await controller.start("agent", "go", scope);
    await controller.apply();
    await controller.decideContext("approved");
    await controller.decideTool("approved");
    await controller.apply();
    expect(calls).not.toContain("apply p1");
    await controller.decideProposal("approved");
    expect(controller.getState()).toMatchObject({ phase: "diff", approved: true });
    expect(calls).not.toContain("apply p1");
    await controller.apply();
    expect(controller.getState()).toEqual({ phase: "done", text: "finished", simulated: true, model: "" });
    expect(markup(controller)).toContain("Simulated");
    expect(calls).toEqual([
      "start", "context d1 approved", "tool t1 approved", "proposal p1 d2 approved", "apply p1",
    ]);
  });

  test("rejecting sends the rejection and says nothing happened", async () => {
    const first = fake([context]);
    await first.controller.start("ask", "go", scope);
    await first.controller.decideContext("rejected");
    expect(first.controller.getState()).toEqual({ phase: "idle", notice: "Nothing was sent." });
    expect(first.calls).toContain("context d1 rejected");

    const second = fake([diff]);
    await second.controller.start("edit", "go", scope);
    await second.controller.decideProposal("rejected");
    await second.controller.apply();
    expect(second.calls).toEqual(["start", "proposal p1 d2 rejected"]);
  });

  test("ignores a late answer after cancel, blank requests and invalid responses", async () => {
    const late = fake([context]);
    const pending = late.controller.start("ask", "go", scope);
    await late.controller.cancel();
    await pending;
    expect(late.controller.getState()).toEqual({ phase: "idle", notice: "Cancelled." });

    await late.controller.start("ask", "   ", scope);
    await late.controller.start("ask", "é".repeat(8193), scope);
    expect(late.calls.filter((call) => call === "start")).toHaveLength(1);

    const bad = fake([{ ...tool, call: { ...tool.call, name: "x".repeat(10), extra: true } } as AiStep]);
    await bad.controller.start("ask", "go", scope);
    expect(bad.controller.getState()).toMatchObject({ phase: "error" });
  });
});

describe("AI panel", () => {
  test("reports the written file only when the apply succeeds", async () => {
    for (const [last, expected] of [[done, [diff]], [{ ...done, text: 1 } as unknown as AiStep, []]] as const) {
      const { controller } = fake([context, diff, last]);
      const written: string[] = [];
      controller.onApplied = (path) => written.push(path);
      await controller.start("edit", "hello", { projectId: "one", paths: [], includeGitDiff: false });
      await controller.decideContext("approved");
      await controller.decideProposal("approved");
      await controller.apply();
      expect(written).toEqual(expected.map((step) => (step.kind === "diff" ? step.review.proposal.targetPath : "")));
    }
  });

  test("drops everything from the previous project", async () => {
    const pending = fake([context, diff]);
    pending.controller.setProject("one");
    for (const _ of [context, diff]) {
      await pending.controller.start("ask", "hello", { projectId: "one", paths: [], includeGitDiff: false });
      const before = pending.calls.length;
      pending.controller.setProject("one");
      expect(pending.calls.length).toBe(before);
      expect(pending.controller.getState().phase).not.toBe("idle");
      pending.controller.setProject("two");
      expect(pending.controller.getState()).toEqual({ phase: "idle", notice: "Project changed. The previous request was cleared." });
      expect(pending.calls.length).toBe(before + 1);
      pending.controller.setProject("one");
      expect(pending.controller.getState()).toEqual({ phase: "idle" });
    }
    // A late answer for the old project stays out of the new one.
    const late = fake([context]);
    const started = late.controller.start("ask", "hello", { projectId: "one", paths: [], includeGitDiff: false });
    late.controller.setProject("two");
    await started;
    expect(late.controller.getState().phase).toBe("idle");
  });

  test("shows the outbound content escaped, with provenance and truncation", async () => {
    const { controller } = fake([context]);
    await controller.start("ask", "please", scope);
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
    await first.controller.start("agent", "go", scope);
    expect(markup(first.controller)).toContain("Sub");

    const second = fake([diff]);
    await second.controller.start("edit", "go", scope);
    expect(markup(second.controller, true)).toMatch(/disabled=""[^>]*>Approve/);
    expect(markup(second.controller)).toMatch(/<button>Approve/);
  });
});

describe("AI client", () => {
  test("sends the session id, runs calls in order and refuses bad answers", async () => {
    const sent: [string, object][] = [];
    const answers: unknown[] = [
      { sessionId: "s1", kind: "context", digest: "d".repeat(64), pack: context.preview.pack, entries: context.preview.entries, destination: "" },
      { sessionId: "s1", kind: "done", text: "x", simulated: true, model: "" },
      { sessionId: "s1", kind: "done" },
    ];
    const client = createAiClient(async (command, payload) => {
      sent.push([command, payload.args]);
      return command === "ai_cancel" ? null : answers.shift();
    });
    const first = client.start({ ...scope, paths: ["src/a.bas"], mode: "ask", prompt: "go" });
    const cancelled = client.cancel();
    expect((await first).kind).toBe("context");
    await cancelled;
    expect((await client.decideContext("d1", "approved")).kind).toBe("done");
    await expect(client.decideTool("t1", "approved")).rejects.toThrow(/invalid response/);
    expect(sent.map(([command]) => command)).toEqual(["ai_context_preview", "ai_cancel", "ai_context_decide", "ai_tool_decide"]);
    expect(sent[0]?.[1]).toMatchObject({ projectId: "prj", files: [{ path: "src/a.bas" }] });
    expect(sent[2]?.[1]).toEqual({ sessionId: "s1", digest: "d1", decision: "approved" });
  });

  test("cancels a request that is still waiting, without queueing behind it", async () => {
    const sent: string[] = [];
    let answer: (value: unknown) => void = () => undefined;
    const client = createAiClient(async (command) => {
      sent.push(command);
      return command === "ai_cancel" ? null : new Promise((resolve) => { answer = resolve; });
    });
    const waiting = client.decideContext("d1", "approved");
    await new Promise((resolve) => setTimeout(resolve));
    const cancelled = client.cancel();
    expect(sent).toEqual(["ai_context_decide", "ai_cancel"]);
    answer({ sessionId: "s1", kind: "done", text: "Stopped: cancelled.", simulated: false, model: "m" });
    await waiting;
    await cancelled;
    expect(sent).toEqual(["ai_context_decide", "ai_cancel", "ai_cancel"]);
  });
});
