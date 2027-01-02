// State of one AI request. The panel decides nothing: it shows what the
// backend returns and reports the operator's choice. Rust owns policy.
import { ai } from "../../../../packages/protocol/src/index";
import type {
  AiDiffProposal, AiModelSettings, AiMode, AiToolCall, ConsentDecision, ContextItem, ContextPack,
} from "../../../../packages/protocol/src/ai.generated";

export const MAX_PROMPT_BYTES = 16384;

export interface ContextPreview {
  readonly pack: ContextPack;
  /** Identifies exactly what was shown; approval is bound to it. */
  readonly digest: string;
  /** Model and endpoint it would go to; empty for the simulated answer. */
  readonly destination: string;
  readonly entries: readonly { readonly item: ContextItem; readonly content: string }[];
}

export interface DiffReview {
  readonly proposal: AiDiffProposal;
  readonly before: string;
  readonly after: string;
  readonly digest: string;
}

export type AiStep =
  | { readonly kind: "context"; readonly preview: ContextPreview }
  | { readonly kind: "tool"; readonly call: AiToolCall; readonly arguments: string }
  | { readonly kind: "diff"; readonly review: DiffReview }
  | { readonly kind: "done"; readonly text: string; readonly simulated: boolean; readonly model: string };

/** What the operator chose to include besides the request. */
export interface AiScope {
  readonly projectId: string;
  /** Saved project files, by project-relative path. */
  readonly paths: readonly string[];
  readonly includeGitDiff: boolean;
}

export interface AiClient {
  start(request: AiScope & { mode: AiMode; prompt: string }): Promise<AiStep>;
  decideContext(digest: string, decision: ConsentDecision): Promise<AiStep>;
  decideTool(toolCallId: string, decision: ConsentDecision): Promise<AiStep>;
  decideProposal(proposalId: string, digest: string, decision: ConsentDecision): Promise<void>;
  applyProposal(proposalId: string): Promise<AiStep>;
  cancel(): Promise<void>;
  settings(): Promise<AiModelSettings>;
  saveSettings(settings: AiModelSettings): Promise<AiModelSettings>;
}

export type AiState =
  | { readonly phase: "unavailable" }
  | { readonly phase: "idle"; readonly notice?: string }
  | { readonly phase: "working"; readonly label: string; readonly cancellable: boolean }
  | { readonly phase: "context"; readonly preview: ContextPreview; readonly prompt: string }
  | { readonly phase: "tool"; readonly call: AiToolCall; readonly arguments: string }
  | { readonly phase: "diff"; readonly review: DiffReview; readonly approved: boolean }
  | { readonly phase: "done"; readonly text: string; readonly simulated: boolean; readonly model: string }
  | { readonly phase: "error"; readonly message: string };

/** A backend answer that does not match the contract is never displayed. */
function checked(step: AiStep): AiStep {
  const valid =
    step.kind === "context"
      ? ai.isContextPack(step.preview.pack) && step.preview.entries.length === step.preview.pack.items.length
      : step.kind === "tool"
        ? ai.isAiToolCall(step.call)
        : step.kind === "diff"
          ? ai.isAiDiffProposal(step.review.proposal)
          : typeof step.text === "string";
  if (!valid) throw new Error("The AI service returned an invalid response.");
  return step;
}

const APPLYING = "Applying…";

export class AiController {
  #state: AiState;
  #prompt = "";
  #projectId: string | undefined;
  /** Told which project file an apply wrote, so an open editor can reload it. */
  onApplied: ((relativePath: string) => void) | undefined;
  /** Bumped by every new action, so a late answer cannot revive old state. */
  #generation = 0;
  readonly #listeners = new Set<() => void>();

  constructor(private readonly client: AiClient | undefined) {
    this.#state = client ? { phase: "idle" } : { phase: "unavailable" };
  }

  readonly getState = (): AiState => this.#state;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  loadSettings(): Promise<AiModelSettings> | undefined {
    return this.client?.settings();
  }

  saveSettings(settings: AiModelSettings): Promise<AiModelSettings> | undefined {
    return this.client?.saveSettings(settings);
  }

  /** Nothing from one project may be shown or applied from another. */
  setProject(projectId: string | undefined): void {
    if (projectId === this.#projectId) return;
    this.#projectId = projectId;
    this.#prompt = "";
    const state = this.#state;
    if (state.phase === "unavailable") return;
    if (state.phase === "idle") {
      if (state.notice) this.#set({ phase: "idle" });
      return;
    }
    // A write already under way cannot be called back, so say so.
    const applying = state.phase === "working" && state.label === APPLYING;
    const notice = applying
      ? "Project changed. The change being applied may still be written."
      : "Project changed. The previous request was cleared.";
    void this.#dismiss(notice, (client) => client.cancel());
  }

  async start(mode: AiMode, prompt: string, scope: AiScope): Promise<void> {
    const { phase } = this.#state;
    if (phase !== "idle" && phase !== "done" && phase !== "error") return;
    const bytes = new TextEncoder().encode(prompt).length;
    if (!prompt.trim() || bytes > MAX_PROMPT_BYTES) return;
    this.#prompt = prompt;
    await this.#run("Collecting context…", true, (client) => client.start({ ...scope, mode, prompt }));
  }

  async decideContext(decision: ConsentDecision): Promise<void> {
    if (this.#state.phase !== "context") return;
    const { digest } = this.#state.preview;
    if (decision === "approved") {
      await this.#run("Waiting for the provider…", true, (client) => client.decideContext(digest, decision));
    } else {
      await this.#dismiss("Nothing was sent.", (client) => client.decideContext(digest, decision));
    }
  }

  async decideTool(decision: ConsentDecision): Promise<void> {
    if (this.#state.phase !== "tool") return;
    const { toolCallId } = this.#state.call;
    await this.#run("Working…", true, (client) => client.decideTool(toolCallId, decision));
  }

  async decideProposal(decision: ConsentDecision): Promise<void> {
    const state = this.#state;
    if (state.phase !== "diff" || state.approved || !this.client) return;
    const { proposal, digest } = state.review;
    if (decision === "rejected") {
      await this.#dismiss("Proposal rejected. No file was changed.", (client) =>
        client.decideProposal(proposal.proposalId, digest, decision));
      return;
    }
    const current = ++this.#generation;
    this.#set({ phase: "working", label: "Recording approval…", cancellable: false });
    try {
      await this.client.decideProposal(proposal.proposalId, digest, decision);
      if (current === this.#generation) this.#set({ phase: "diff", review: state.review, approved: true });
    } catch (error) {
      this.#fail(current, error);
    }
  }

  /** The second step after approval. Not cancellable: the write may happen. */
  async apply(): Promise<void> {
    if (this.#state.phase !== "diff" || !this.#state.approved) return;
    const { proposalId, targetPath } = this.#state.review.proposal;
    await this.#run(APPLYING, false, (client) => client.applyProposal(proposalId));
    if (this.getState().phase === "done") this.onApplied?.(targetPath);
  }

  async cancel(): Promise<void> {
    const state = this.#state;
    if (state.phase === "unavailable" || (state.phase === "working" && !state.cancellable)) return;
    await this.#dismiss("Cancelled.", (client) => client.cancel());
  }

  async #run(label: string, cancellable: boolean, action: (client: AiClient) => Promise<AiStep>): Promise<void> {
    if (!this.client) return;
    const current = ++this.#generation;
    this.#set({ phase: "working", label, cancellable });
    try {
      const step = checked(await action(this.client));
      if (current !== this.#generation) return;
      if (step.kind === "context") this.#set({ phase: "context", preview: step.preview, prompt: this.#prompt });
      else if (step.kind === "tool") this.#set({ phase: "tool", call: step.call, arguments: step.arguments });
      else if (step.kind === "diff") this.#set({ phase: "diff", review: step.review, approved: false });
      else this.#set({ phase: "done", text: step.text, simulated: step.simulated, model: step.model });
    } catch (error) {
      this.#fail(current, error);
    }
  }

  async #dismiss(notice: string, action: (client: AiClient) => Promise<unknown>): Promise<void> {
    if (!this.client) return;
    const current = ++this.#generation;
    this.#set({ phase: "idle", notice });
    try {
      await action(this.client);
    } catch (error) {
      this.#fail(current, error);
    }
  }

  #fail(current: number, error: unknown): void {
    if (current !== this.#generation) return;
    const message = typeof error === "string" ? error : error instanceof Error ? error.message : "The AI request failed.";
    this.#set({ phase: "error", message });
    // The backend may still hold the failed request; release it.
    void this.client?.cancel().catch(() => undefined);
  }

  #set(state: AiState): void {
    this.#state = state;
    for (const listener of this.#listeners) listener();
  }
}
