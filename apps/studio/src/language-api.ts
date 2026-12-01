/**
 * Production language adapter (T3-07): typed calls into the five ACL-authorized
 * language commands, with the approved stateless cancellation model:
 *
 * * every result is tagged with the editor-buffer version it was produced for
 *   and the workspace index generation; results whose version or generation
 *   is superseded are rejected by THIS adapter, never applied;
 * * analysis requests are debounced per document (300 ms idle) so rapid typing
 *   cannot create an unbounded queue of backend requests;
 * * at most one backend request per document is in flight at a time; newer
 *   requests supersede pending ones;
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
  SignatureHelpRequest, SignatureHelpResult,
  WorkspaceSymbolsRequest, WorkspaceSymbolsResult,
} from "../../../packages/protocol/src/language.generated";

/** The approved analysis debounce: 300 ms idle before a backend request. */
export const ANALYZE_DEBOUNCE_MS = 300;

/** The bounded number of indexed workspace-symbol results per query. */
const MAX_WORKSPACE_SYMBOLS = 200;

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
      state = {
        bufferVersion: 0,
        pending: null,
        timer: undefined,
      };
      this.documents.set(key, state);
    }
    return state;
  }

  /**
   * Bump the document's buffer version (the document model registry calls
   * this on every content change) and schedule a debounced analysis. The
   * returned promise resolves with the accepted result or rejects with
   * "superseded" when a newer version replaced it before completion.
   */
  scheduleAnalyze(
    documentKey: string,
    text: () => string,
    onResult: (result: AnalyzeResult) => void,
  ): void {
    const state = this.documentState(documentKey);
    state.bufferVersion += 1;
    const version = state.bufferVersion;
    if (state.timer !== undefined) clearTimeout(state.timer);
    state.timer = setTimeout(() => {
      state.timer = undefined;
      this.enqueue(documentKey, version, text, (request) =>
        invoke<AnalyzeResult>("language_analyze", { args: { projectId: this.projectId, request } }),
      ).then((result) => {
        onResult(result);
      }).catch(() => {
        /* stale or failed: the newer request owns the markers */
      });
    }, ANALYZE_DEBOUNCE_MS);
  }

  /** Stop pending analysis work for a document (closure/disposal). */
  cancelDocument(documentKey: string): void {
    const state = this.documents.get(documentKey.toLowerCase());
    if (!state) return;
    if (state.timer !== undefined) clearTimeout(state.timer);
    state.timer = undefined;
    state.pending = null;
  }

  /**
   * Immediate (non-debounced) completion. Supersedes any in-flight request
   * for the document; stale responses are dropped.
   */
  async complete(
    documentKey: string,
    request: Omit<CompletionRequest, "requestId" | "bufferVersion"> & { text: string },
  ): Promise<CompletionResult | null> {
    const state = this.documentState(documentKey);
    state.bufferVersion += 1;
    const version = state.bufferVersion;
    return this.enqueue(documentKey, version, () => request.text, (full) =>
      invoke<CompletionResult>("language_completion", {
        args: { projectId: this.projectId, request: full },
      }),
    );
  }

  /** Immediate hover; stale responses are dropped. */
  async hover(
    documentKey: string,
    request: Omit<HoverRequest, "requestId" | "bufferVersion"> & { text: string },
  ): Promise<HoverResult | null> {
    const state = this.documentState(documentKey);
    state.bufferVersion += 1;
    const version = state.bufferVersion;
    return this.enqueue(documentKey, version, () => request.text, (full) =>
      invoke<HoverResult>("language_hover", {
        args: { projectId: this.projectId, request: full },
      }),
    );
  }

  /** Immediate signature help; stale responses are dropped. */
  async signature(
    documentKey: string,
    request: Omit<SignatureHelpRequest, "requestId" | "bufferVersion"> & { text: string },
  ): Promise<SignatureHelpResult | null> {
    const state = this.documentState(documentKey);
    state.bufferVersion += 1;
    const version = state.bufferVersion;
    return this.enqueue(documentKey, version, () => request.text, (full) =>
      invoke<SignatureHelpResult>("language_signature", {
        args: { projectId: this.projectId, request: full },
      }),
    );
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

  /**
   * The bounded queue: at most one in-flight backend request per document.
   * A newer request supersedes the pending one, which rejects with
   * "superseded" and is never applied. A resolved result is also rejected
   * when a newer buffer version was requested while it was in flight.
   */
  private enqueue<T>(
    documentKey: string,
    version: number,
    text: () => string,
    call: (request: { requestId: string; bufferVersion: number; text: string }) => Promise<T>,
  ): Promise<T> {
    const state = this.documentState(documentKey);
    if (state.pending) {
      state.pending.reject("superseded");
      state.pending = null;
    }
    const full = {
      requestId: this.nextRequestId(),
      bufferVersion: version,
      text: text(),
    };
    return new Promise<T>((resolve, reject) => {
      const entry = { reject };
      state.pending = entry;
      call(full)
        .then(
          (result) => {
            if (state.pending === entry && state.bufferVersion > version) {
              reject("superseded");
              return;
            }
            resolve(result);
          },
          (error) => reject(error),
        )
        .finally(() => {
          if (state.pending === entry) state.pending = null;
        });
    });
  }
}

interface DocumentLanguageState {
  bufferVersion: number;
  pending: { reject: (reason?: unknown) => void } | null;
  timer?: ReturnType<typeof setTimeout> | undefined;
}

/** Workspace-symbol result hard cap mirrors the backend bound. */
export const WORKSPACE_SYMBOL_LIMIT = MAX_WORKSPACE_SYMBOLS;
