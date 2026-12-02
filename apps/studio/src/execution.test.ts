import { describe, expect, it } from "vitest";
import {
  createInitialExecutionState,
  runMockBatchClient,
  runMockExecution,
  startMockDebugSession,
  stepMockDebugSession,
} from "./execution/model";

describe("Phase 5 Execution & Debug UI model (T5-07)", () => {
  it("runs mock execution, locks on UNKNOWN, and requires reconciliation", () => {
    let state = createInitialExecutionState();
    const ok = runMockExecution(state, "mock", "Main.Run");
    expect(ok.result.lifecycle).toBe("completed");
    expect(ok.result.rpcOutcome).toBe("SUCCEEDED");
    state = ok.nextState;

    const unk = runMockExecution(state, "mock", "mock.unknown");
    expect(unk.result.lifecycle).toBe("unknown");
    expect(unk.result.recoveryRequired).toBe(true);
    state = unk.nextState;

    const blocked = runMockExecution(state, "mock", "Main.Run");
    expect(blocked.result.errorCode).toBe("EXEC_RECOVERY_REQUIRED");

    const vba = runMockExecution(createInitialExecutionState(), "vba", "Main.Run");
    expect(vba.result.errorCode).toBe("EXEC_RUNTIME_UNSUPPORTED");
  });

  it("runs mock debug session and rejects native VBA debugging", () => {
    const vba = startMockDebugSession("vba", "Main.Run", []);
    expect(vba.state).toBe("unsupported");

    const dbg = startMockDebugSession("mock", "Main.Run", []);
    expect(dbg.state).toBe("paused");
    const stepped = stepMockDebugSession(dbg, "stepOver");
    expect(stepped.frames[0]?.line).toBe(2);
    const ended = stepMockDebugSession(stepped, "terminate");
    expect(ended.state).toBe("terminated");
  });

  it("enforces batch collision policies", () => {
    const res = runMockBatchClient("fail", new Set(["dist/a.out"]), [
      { itemId: "1", sourcePath: "src/a.bas", outputPath: "dist/a.out" },
      { itemId: "2", sourcePath: "src/b.bas", outputPath: "dist/b.out" },
    ]);
    expect(res.completedCount).toBe(1);
    expect(res.failedCount).toBe(1);
    expect(res.results[0]?.outcome).toBe("collisionRefused");
  });
});
