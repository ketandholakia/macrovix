/**
 * Production language adapter (T3-07): typed calls into the five ACL-authorized
 * language commands, with the approved stateless cancellation model:
 *
 * * the buffer version of every request is the authoritative Monaco model
 *   version the caller observed — it is never invented here, so a completion
 *   triggered by the same editing step can never invalidate the analysis for
 *   that same buffer version;
 * * results whose buffer version is older than the newest version requested
 *   for the document are rejected by THIS adapter and never applied;
 * * analysis requests are debounced per document (300 ms idle) so rapid typing
 *   cannot create an unbounded queue of backend requests;
 * * at most one analysis request per document is in flight; a newer scheduled
 *   analysis is queued behind it and supersedes it (bounded concurrency);
 * * the document text sent to the backend is the current unsaved editor
 *   buffer, so backend analysis is authoritative over any disk snapshot;
 * * backend work itself is stateless and bounded (2 MiB cap, bounded
 *   diagnostics/completions, bounded parser recursion enforced in Rust).
 */
import { invoke } from "@tauri-apps/api/core";
import type {
  AnalyzeRequest, AnalyzeResult,
  CompletionRequest, CompletionResult,
  HoverRequest, HoverResult,
  RenameImpactRequest, RenameImpactResult,
  SignatureHelpRequest, SignatureHelpResult,
  WorkspaceSymbolsRequest, WorkspaceSymbolsResult,
} from "../../../packages/protocol/src/language.generated";

/** The approved analysis debounce: 300 ms idle before a backend request. */
export const ANALYZE_DEBOUNCE_MS = 300;

/** The bounded number of indexed workspace-symbol results per query. */
const MAX_WORKSPACE_SYMBOLS = 200;

/** Analysis input: the live buffer text plus its authoritative model version. */
export type AnalysisInput = Pick<AnalyzeRequest, "documentKey" | "bufferVersion"> & { text: string };

export class LanguageAdapter {
  private projectId: string;
  /** Per-document request state keyed by document key (case-insensitive). */
  private documents = new Map<string, DocumentLanguageState>();
  /** The latest workspace index generation observed per project. */
  private generation = 0;
  private requestId = 0;

  constructor(projectId: string) {
    this.projectId = projectId;
  }

  /** The next monotonically increasing request identity. */
  private nextRequestId(): string {
    this.requestId += 1;
    return `lang-${this.requestId}`;
  }

  private documentState(documentKey: string): DocumentLanguageState {
    const key = documentKey.toLowerCase();
    let state = this.documents.get(key);
    if (!state) {
      state = { sequence: 0, latestVersion: 0, inFlight: false, tail: Promise.resolve() };
      this.documents.set(key, state);
    }
    return state;
  }

  /**
   * Schedule a debounced analysis for the current unsaved buffer. The
   * callback receives only an accepted result: one produced for a buffer
   * version that is still the newest requested version for the document.
   */
  scheduleAnalyze(input: AnalysisInput, onResult: (result: AnalyzeResult) => void): void {
    const state = this.documentState(input.documentKey);
    state.latestVersion = Math.max(state.latestVersion, input.bufferVersion);
    if (state.timer !== undefined) clearTimeout(state.timer);
    const sequence = ++state.sequence;
    state.timer = setTimeout(() => {
      state.timer = undefined;
      this.runAnalysis(state, sequence, input, onResult);
    }, ANALYZE_DEBOUNCE_MS);
  }

  /** Stop pending analysis work for a document (closure/disposal). */
  cancelDocument(documentKey: string): void {
    const state = this.documents.get(documentKey.toLowerCase());
    if (!state) return;
    if (state.timer !== undefined) clearTimeout(state.timer);
    state.timer = undefined;
    state.queued = undefined;
    // Invalidate any in-flight analysis: its result must not be applied.
    state.sequence += 1;
  }

  /**
   * Immediate (non-debounced) completion. A response produced for a buffer
   * version superseded by a newer request is rejected (resolves to null).
   */
  async complete(
    documentKey: string,
    request: Omit<CompletionRequest, "requestId"> & { text: string },
  ): Promise<CompletionResult | null> {
    return this.immediate<CompletionResult>("language_completion", documentKey, request);
  }

  /** Immediate hover; superseded responses resolve to null. */
  async hover(
    documentKey: string,
    request: Omit<HoverRequest, "requestId"> & { text: string },
  ): Promise<HoverResult | null> {
    return this.immediate<HoverResult>("language_hover", documentKey, request);
  }

  /** Immediate signature help; superseded responses resolve to null. */
  async signature(
    documentKey: string,
    request: Omit<SignatureHelpRequest, "requestId"> & { text: string },
  ): Promise<SignatureHelpResult | null> {
    return this.immediate<SignatureHelpResult>("language_signature", documentKey, request);
  }

  /**
   * Workspace symbol search against the project index. Results whose index
   * generation is older than the latest observed generation are rejected.
   */
  async workspaceSymbols(query: string): Promise<WorkspaceSymbolsResult | null> {
    const request: WorkspaceSymbolsRequest = {
      requestId: this.nextRequestId(),
      bufferVersion: this.generation,
      query,
    };
    const result = await invoke<WorkspaceSymbolsResult>("language_workspace_symbols", {
      args: { projectId: this.projectId, request },
    });
    if (result.generation < this.generation) {
      // A superseded index generation: reject instead of applying.
      return null;
    }
    this.generation = result.generation;
    return result;
  }

  /** Report lexical rename candidates only; this command never edits source. */
  async renameImpact(
    request: Omit<RenameImpactRequest, "workspaceId">,
  ): Promise<RenameImpactResult> {
    return invoke<RenameImpactResult>("language_rename_impact", {
      args: { workspaceId: this.projectId, ...request },
    });
  }

  /** Forget a document's language state (closure/disposal). */
  forget(documentKey: string): void {
    this.cancelDocument(documentKey);
    this.documents.delete(documentKey.toLowerCase());
  }

  /** Forget every document's language state (project detach/workspace switch). */
  forgetAll(): void {
    for (const key of [...this.documents.keys()]) {
      this.cancelDocument(key);
    }
    this.documents.clear();
  }

  /** One in-flight analysis per document; only the newest scheduled one runs. */
  private runAnalysis(
    state: DocumentLanguageState,
    sequence: number,
    input: AnalysisInput,
    onResult: (result: AnalyzeResult) => void,
  ): void {
    if (state.inFlight) {
      state.queued = { sequence, input, onResult };
      return;
    }
    state.inFlight = true;
    const request = { ...input, requestId: this.nextRequestId() };
    invoke<AnalyzeResult>("language_analyze", {
      args: { projectId: this.projectId, request },
    })
      .then((result) => {
        if (state.sequence === sequence) onResult(result);
      })
      .catch(() => {
        /* failed request: no markers are applied for this version */
      })
      .finally(() => {
        state.inFlight = false;
        const next = state.queued;
        state.queued = undefined;
        if (next) this.runAnalysis(state, next.sequence, next.input, next.onResult);
      });
  }

  /** Immediate request with request identity, per-document serialization and
   * monotonic version gating: at most one backend request per document is in
   * flight, and a response superseded by a newer buffer version resolves to
   * null instead of being applied. */
  private async immediate<T>(
    command: string,
    documentKey: string,
    request: { bufferVersion: number; text: string } & Record<string, unknown>,
  ): Promise<T | null> {
    const state = this.documentState(documentKey);
    const version = request.bufferVersion;
    state.latestVersion = Math.max(state.latestVersion, version);
    const run = async (): Promise<T | null> => {
      const full = { ...request, requestId: this.nextRequestId() };
      const result = await invoke<T>(command, {
        args: { projectId: this.projectId, request: full },
      });
      if (version < state.latestVersion) {
        // A newer buffer version was requested while this one was in flight.
        return null;
      }
      return result;
    };
    const chained = state.tail.then(run, run);
    state.tail = chained.then(
      () => undefined,
      () => undefined,
    );
    return chained;
  }
}

interface DocumentLanguageState {
  /** Monotonic analysis sequence: only the newest scheduled analysis applies. */
  sequence: number;
  /** The newest buffer version requested for this document. */
  latestVersion: number;
  inFlight: boolean;
  /** Serial tail of immediate (completion/hover/signature) requests. */
  tail: Promise<unknown>;
  timer?: ReturnType<typeof setTimeout> | undefined;
  queued?: {
    sequence: number;
    input: AnalysisInput;
    onResult: (result: AnalyzeResult) => void;
  } | undefined;
}

/** Workspace-symbol result hard cap mirrors the backend bound. */
export const WORKSPACE_SYMBOL_LIMIT = MAX_WORKSPACE_SYMBOLS;
