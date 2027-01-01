// The AI commands (T6-08). Each answer is checked against the contract before
// the panel sees it, and calls run one at a time so a cancel cannot overtake
// the request it cancels.
import { invoke } from "@tauri-apps/api/core";
import { ai } from "../../../../packages/protocol/src/index";
import type { AiClient, AiStep } from "./model";

type Invoke = (command: string, payload: { args: object }) => Promise<unknown>;

const INVALID = "The AI service returned an invalid response.";

export function createAiClient(send: Invoke = invoke): AiClient {
  let sessionId = "";
  let queue: Promise<unknown> = Promise.resolve();
  let inFlight = false;

  const call = <T>(command: string, args: () => object, read: (value: unknown) => T): Promise<T> => {
    const result = queue.then(async () => {
      inFlight = true;
      try {
        return read(await send(command, { args: args() }));
      } finally {
        inFlight = false;
      }
    });
    queue = result.catch(() => undefined);
    return result;
  };

  const settings = (value: unknown) => {
    if (ai.isAiModelSettings(value)) return value;
    throw new Error(INVALID);
  };

  const step = (value: unknown): AiStep => {
    if (ai.isAiContextStep(value) && value.kind === "context") {
      sessionId = value.sessionId;
      const { pack, digest, entries, destination } = value;
      return { kind: "context", preview: { pack, digest, entries, destination } };
    }
    if (ai.isAiToolStep(value) && value.kind === "tool") {
      return { kind: "tool", call: value.call, arguments: value.arguments };
    }
    if (ai.isAiDiffStep(value) && value.kind === "diff") {
      const { proposal, before, after, digest } = value;
      return { kind: "diff", review: { proposal, before, after, digest } };
    }
    if (ai.isAiDoneStep(value) && value.kind === "done") {
      return { kind: "done", text: value.text, simulated: value.simulated, model: value.model };
    }
    throw new Error(INVALID);
  };

  return {
    start: ({ mode, prompt, projectId, paths, includeGitDiff }) =>
      call("ai_context_preview", () => ({
        schemaVersion: 1, projectId, mode, prompt, files: paths.map((path) => ({ path })), includeGitDiff,
      }), step),
    decideContext: (digest, decision) =>
      call("ai_context_decide", () => ({ sessionId, digest, decision }), step),
    decideTool: (toolCallId, decision) =>
      call("ai_tool_decide", () => ({ sessionId, toolCallId, decision }), step),
    decideProposal: (proposalId, digest, decision) =>
      call("ai_proposal_decide", () => ({ sessionId, proposalId, digest, decision }), () => undefined),
    applyProposal: (proposalId) =>
      call("ai_proposal_apply", () => ({ sessionId, proposalId }), step),
    // An empty id means whatever is in progress, for a preview not yet answered.
    cancel: () => {
      // A request already sent may be waiting on a model, so the signal goes
      // at once; the queued call then releases whatever was left behind.
      if (inFlight) void send("ai_cancel", { args: { sessionId: "" } }).catch(() => undefined);
      return call("ai_cancel", () => ({ sessionId: "" }), () => undefined);
    },
    settings: async () => settings(await (send as (command: string) => Promise<unknown>)("ai_settings_get")),
    saveSettings: async (next) => settings(await send("ai_settings_set", { args: next })),
  };
}
