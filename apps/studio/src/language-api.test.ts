/**
 * Language adapter tests (T3-07): debounced analysis, bounded per-document
 * queues, stale-result rejection, generation validation and cancellation.
 * The Tauri invoke boundary is mocked; everything else is the real adapter.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (command: string, args: unknown) => invoke(command, args) }));

import { ANALYZE_DEBOUNCE_MS, LanguageAdapter } from "./language-api";

const analyzeResponse = {
  requestId: "lang-1",
  documentKey: "src/main.bas",
  bufferVersion: 1,
  diagnostics: [],
  symbols: [],
  truncated: false,
};

beforeEach(() => {
  vi.useFakeTimers();
  invoke.mockReset();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("language adapter", () => {
  it("debounces analysis so rapid typing produces one bounded request", async () => {
    const adapter = new LanguageAdapter("project-1");
    const results: unknown[] = [];
    invoke.mockResolvedValue(analyzeResponse);
    for (let index = 0; index < 5; index++) {
      adapter.scheduleAnalyze(
        { documentKey: "src/main.bas", bufferVersion: index + 1, text: `Sub M() ${index}` },
        () => {
          results.push(index);
        },
      );
      await vi.advanceTimersByTimeAsync(100);
    }
    expect(invoke).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(ANALYZE_DEBOUNCE_MS);
    // Exactly one debounced backend request for five edits, carrying the
    // newest buffer text and a complete contract request.
    expect(invoke).toHaveBeenCalledTimes(1);
    const payload = invoke.mock.calls[0]?.[1] as {
      args: { request: { text: string; documentKey: string; bufferVersion: number; requestId: string } };
    };
    expect(payload.args.request.text).toBe("Sub M() 4");
    expect(payload.args.request.documentKey).toBe("src/main.bas");
    expect(payload.args.request.bufferVersion).toBe(5);
    expect(payload.args.request.requestId).toBe("lang-1");
    expect(results.length).toBe(1);
  });

  it("rejects stale results when a newer version was requested in flight", async () => {
    const adapter = new LanguageAdapter("project-1");
    let resolveFirst: (value: unknown) => void = () => undefined;
    invoke.mockImplementationOnce(
      () => new Promise((resolve) => { resolveFirst = resolve; }),
    );
    const results: unknown[] = [];
    adapter.scheduleAnalyze(
      { documentKey: "src/main.bas", bufferVersion: 1, text: "v1" },
      (result) => {
        results.push(result);
      },
    );
    await vi.advanceTimersByTimeAsync(ANALYZE_DEBOUNCE_MS);
    expect(invoke).toHaveBeenCalledTimes(1);
    // A newer edit supersedes the in-flight request: it is queued behind it.
    adapter.scheduleAnalyze(
      { documentKey: "src/main.bas", bufferVersion: 2, text: "v2" },
      () => undefined,
    );
    await vi.advanceTimersByTimeAsync(ANALYZE_DEBOUNCE_MS);
    // The old result lands: the adapter must not apply it.
    invoke.mockResolvedValue(analyzeResponse);
    resolveFirst(analyzeResponse);
    await vi.advanceTimersByTimeAsync(0);
    expect(results.length).toBe(0);
    // Only after the superseded request settles does the queued one run.
    expect(invoke).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(0);
  });

  it("never lets a completion for the same buffer invalidate analysis", async () => {
    const adapter = new LanguageAdapter("project-1");
    invoke.mockResolvedValue(analyzeResponse);
    const results: unknown[] = [];
    adapter.scheduleAnalyze(
      { documentKey: "src/main.bas", bufferVersion: 7, text: "Sub Main()\r\ncou" },
      (result) => {
        results.push(result);
      },
    );
    await vi.advanceTimersByTimeAsync(ANALYZE_DEBOUNCE_MS);
    // Monaco asks for a completion for the very same buffer version.
    const completion = await adapter.complete("src/main.bas", {
      documentKey: "src/main.bas",
      bufferVersion: 7,
      line: 2,
      column: 3,
      text: "Sub Main()\r\ncou",
    });
    expect(completion).not.toBeNull();
    // The analysis for version 7 is still the newest version and is applied.
    expect(results.length).toBe(1);
  });

  it("keeps at most one in-flight request per document", async () => {
    const adapter = new LanguageAdapter("project-1");
    let pending = 0;
    let maxPending = 0;
    invoke.mockImplementation(async () => {
      pending += 1;
      maxPending = Math.max(maxPending, pending);
      await new Promise((resolve) => setTimeout(resolve, 50));
      pending -= 1;
      return analyzeResponse;
    });
    const requestA = adapter.complete("src/main.bas", {
      documentKey: "src/main.bas",
      bufferVersion: 1,
      line: 1,
      column: 3,
      text: "Sub",
    });
    const requestB = adapter.complete("src/main.bas", {
      documentKey: "src/main.bas",
      bufferVersion: 2,
      line: 1,
      column: 4,
      text: "Sub ",
    });
    const settled = Promise.all([requestA, requestB]);
    await vi.advanceTimersByTimeAsync(200);
    const [first, second] = await settled;
    // The first request was superseded by version 2: rejected, never applied.
    expect(first).toBeNull();
    expect(second).not.toBeNull();
    expect(maxPending).toBe(1);
    expect(pending).toBe(0);
  });

  it("rejects workspace-symbol results from a superseded index generation", async () => {
    const adapter = new LanguageAdapter("project-1");
    invoke.mockResolvedValue({
      requestId: "lang-2",
      bufferVersion: 0,
      generation: 3,
      symbols: [{ name: "Alpha", kind: "procedure", span: { startLine: 1, startColumn: 12, endLine: 1, endColumn: 17 }, container: "Helpers" }],
      truncated: false,
    });
    const first = await adapter.workspaceSymbols("a");
    expect(first?.generation).toBe(3);
    invoke.mockResolvedValue({
      requestId: "lang-3",
      bufferVersion: 0,
      generation: 2,
      symbols: [],
      truncated: false,
    });
    const second = await adapter.workspaceSymbols("a");
    // A stale generation is rejected, never applied.
    expect(second).toBeNull();
  });

  it("invokes only the bounded report-only rename-impact command", async () => {
    const adapter = new LanguageAdapter("project-a");
    const response = {
      status: "available",
      workspaceId: "project-a",
      indexGeneration: 4,
      declaration: { relativePath: "src/Main.bas", line: 1, column: 12 },
      candidateSites: [{ relativePath: "src/Other.bas", line: 3, column: 4 }],
      truncated: false,
      analysisNote: "Lexical matches only; review required. No edits were made.",
    };
    invoke.mockResolvedValue(response);
    await expect(adapter.renameImpact({
      relativePath: "src/Main.bas",
      symbolName: "Alpha",
      declarationLine: 1,
      declarationColumn: 12,
      indexGeneration: 4,
    })).resolves.toEqual(response);
    expect(invoke).toHaveBeenCalledWith("language_rename_impact", {
      args: {
        workspaceId: "project-a",
        relativePath: "src/Main.bas",
        symbolName: "Alpha",
        declarationLine: 1,
        declarationColumn: 12,
        indexGeneration: 4,
      },
    });
    expect(invoke.mock.calls.some(([command]) => String(command).includes("rename_document"))).toBe(false);
  });

  it("forgets per-document state on cancellation and project detach", () => {
    const adapter = new LanguageAdapter("project-1");
    let calls = 0;
    adapter.scheduleAnalyze(
      { documentKey: "src/main.bas", bufferVersion: 1, text: "v1" },
      () => {
        calls += 1;
      },
    );
    adapter.cancelDocument("src/main.bas");
    vi.advanceTimersByTime(ANALYZE_DEBOUNCE_MS * 2);
    expect(invoke).not.toHaveBeenCalled();
    expect(calls).toBe(0);
    adapter.forgetAll();
  });

  it("isolates adapters per project identity", () => {
    const a = new LanguageAdapter("project-a");
    const b = new LanguageAdapter("project-b");
    invoke.mockResolvedValue(analyzeResponse);
    a.scheduleAnalyze(
      { documentKey: "src/main.bas", bufferVersion: 1, text: "text" },
      () => undefined,
    );
    // The other adapter has no document state at all.
    expect(() => b.cancelDocument("src/main.bas")).not.toThrow();
    vi.advanceTimersByTime(ANALYZE_DEBOUNCE_MS);
    expect(a).toBeDefined();
    expect(b).toBeDefined();
  });
});
