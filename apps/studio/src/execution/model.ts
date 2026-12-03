import type {
  BatchCollisionPolicy,
  BatchRunResult,
  BreakpointSpec,
  DebugSessionStatus,
  DebugStepKind,
  ExecutionResult,
  RuntimeDescriptor,
  RuntimeKind,
} from "../../../../packages/protocol/src/execution.generated";

export const RUNTIME_CATALOG: readonly RuntimeDescriptor[] = [
  {
    id: "mock-runtime",
    kind: "mock",
    displayName: "Mock Runtime (Offline Simulated)",
    provenance: "mock-simulated-v1",
    capabilityState: "simulated",
    supportsDebug: true,
    supportsBatch: true,
  },
  {
    id: "vba-native",
    kind: "vba",
    displayName: "CorelDRAW VBA (Requires T5-08 Qualification)",
    provenance: "unqualified",
    capabilityState: "unsupported",
    supportsDebug: false,
    supportsBatch: false,
  },
  {
    id: "dotnet-worker",
    kind: "dotnet",
    displayName: ".NET 10.0.15 Synthetic Worker (Restricted Stage B)",
    provenance: "5AFEE2B69A204504B1E4CEE3ABDBE5572726CC063F0AC74FD7DC1A5E32BC68D1",
    capabilityState: "verified",
    supportsDebug: false,
    supportsBatch: false,
  },
  {
    id: "python-worker",
    kind: "python",
    displayName: "Python 3.13.16 Workspace Worker (Restricted Stage E)",
    provenance: "31FE10B4ED82A2F960AF0EF9931F46A4B84FF286F8B6FFD9DEE098CF4F10F17F",
    capabilityState: "verified",
    supportsDebug: false,
    supportsBatch: false,
  },
  {
    id: "js-worker",
    kind: "javascript",
    displayName: "Node v26.13.1 Synthetic Worker (Restricted Stage B)",
    provenance: "03CADCEE7218CFEA39BD3A9FA19C056E24D861E17BBB56266DEBB773456284B0",
    capabilityState: "verified",
    supportsDebug: false,
    supportsBatch: false,
  },
];

export interface MockExecutionState {
  recoveryBlocked: boolean;
  history: readonly ExecutionResult[];
}

export function createInitialExecutionState(): MockExecutionState {
  return { recoveryBlocked: false, history: [] };
}

export function runMockExecution(
  state: MockExecutionState,
  runtime: RuntimeKind,
  entryPoint: string,
): { nextState: MockExecutionState; result: ExecutionResult } {
  const execId = `exec_${state.history.length + 1}`;
  if (state.recoveryBlocked) {
    return {
      nextState: state,
      result: {
        executionId: execId,
        sessionId: "sess_mock",
        runtime,
        lifecycle: "failed",
        rpcOutcome: "NOT_DISPATCHED",
        provenance: "mock-simulated-v1",
        logLineCount: 0,
        logTruncated: false,
        logs: [],
        diagnostics: [],
        recoveryRequired: true,
        errorCode: "EXEC_RECOVERY_REQUIRED",
        errorMessage: "Execution blocked until unresolved UNKNOWN outcome is reconciled.",
      },
    };
  }
  if (runtime !== "mock") {
    return {
      nextState: state,
      result: {
        executionId: execId,
        sessionId: "sess_mock",
        runtime,
        lifecycle: "failed",
        rpcOutcome: "NOT_DISPATCHED",
        provenance: "unqualified",
        logLineCount: 0,
        logTruncated: false,
        logs: [],
        diagnostics: [],
        recoveryRequired: false,
        errorCode: "EXEC_RUNTIME_UNSUPPORTED",
        errorMessage: `Runtime '${runtime}' requires separate T5-05/T5-08 approval.`,
      },
    };
  }

  let result: ExecutionResult;
  if (entryPoint === "mock.unknown") {
    result = {
      executionId: execId,
      sessionId: "sess_mock",
      runtime,
      lifecycle: "unknown",
      rpcOutcome: "UNKNOWN",
      provenance: "mock-simulated-v1",
      logLineCount: 1,
      logTruncated: false,
      logs: [{ sequence: 1, text: "[mock] Outcome uncertain (UNKNOWN); recovery required." }],
      diagnostics: [],
      recoveryRequired: true,
      errorCode: "EXEC_OUTCOME_UNKNOWN",
      errorMessage: "Execution outcome uncertain; reconciliation required.",
    };
  } else if (entryPoint === "mock.fail") {
    result = {
      executionId: execId,
      sessionId: "sess_mock",
      runtime,
      lifecycle: "failed",
      rpcOutcome: "FAILED",
      provenance: "mock-simulated-v1",
      logLineCount: 1,
      logTruncated: false,
      logs: [{ sequence: 1, text: "[mock] Simulated runtime failure." }],
      diagnostics: [{ sequence: 1, level: "error", category: "runtime", message: "Simulated failure", sourcePath: "src/main.bas", line: 1 }],
      recoveryRequired: false,
      errorCode: "EXEC_MOCK_FAILURE",
      errorMessage: "Simulated runtime failure.",
    };
  } else {
    result = {
      executionId: execId,
      sessionId: "sess_mock",
      runtime,
      lifecycle: "completed",
      rpcOutcome: "SUCCEEDED",
      provenance: "mock-simulated-v1",
      logLineCount: 1,
      logTruncated: false,
      logs: [{ sequence: 1, text: `[mock] Completed ${entryPoint} (zero native side effects).` }],
      diagnostics: [],
      recoveryRequired: false,
      errorCode: "",
      errorMessage: "",
    };
  }

  return {
    nextState: {
      recoveryBlocked: result.recoveryRequired,
      history: [result, ...state.history.slice(0, 19)],
    },
    result,
  };
}

export function startMockDebugSession(
  runtime: RuntimeKind,
  entryPoint: string,
  breakpoints: readonly BreakpointSpec[],
): DebugSessionStatus {
  if (runtime !== "mock") {
    return {
      sessionId: "dbg_unsupported",
      runtime,
      provenance: "unqualified",
      state: "unsupported",
      frames: [],
      variables: [],
      message: "Native/external debugging is unsupported in offline mode.",
    };
  }
  return {
    sessionId: "dbg_mock_1",
    runtime: "mock",
    provenance: "mock-simulated-v1",
    state: "paused",
    frames: [
      {
        id: 1,
        name: entryPoint,
        sourcePath: breakpoints[0]?.sourcePath ?? "src/main.bas",
        line: breakpoints[0]?.line ?? 1,
      },
    ],
    variables: [
      { name: "stepIndex", typeName: "Integer", valuePreview: "0" },
      { name: "provenance", typeName: "String", valuePreview: "mock-simulated-v1" },
    ],
    message: "Mock debug session paused.",
  };
}

export function stepMockDebugSession(
  status: DebugSessionStatus,
  action: DebugStepKind,
): DebugSessionStatus {
  if (status.state === "terminated" || status.state === "unsupported") return status;
  if (action === "terminate") {
    return { ...status, state: "terminated", frames: [], variables: [], message: "Mock debug session terminated." };
  }
  const top = status.frames[0];
  const nextLine = (top?.line ?? 1) + 1;
  return {
    ...status,
    frames: top ? [{ ...top, line: nextLine }, ...status.frames.slice(1)] : [],
    variables: [
      { name: "lastAction", typeName: "String", valuePreview: action },
      { name: "line", typeName: "Integer", valuePreview: String(nextLine) },
    ],
    message: `Mock ${action} at line ${nextLine}.`,
  };
}

export function runMockBatchClient(
  collisionPolicy: BatchCollisionPolicy,
  existingOutputs: ReadonlySet<string>,
  items: readonly { itemId: string; sourcePath: string; outputPath: string }[],
): BatchRunResult {
  let completedCount = 0;
  let failedCount = 0;
  const results = items.map((item) => {
    if (existingOutputs.has(item.outputPath) && collisionPolicy === "fail") {
      failedCount += 1;
      return { itemId: item.itemId, outcome: "collisionRefused" as const, detail: `Collision at ${item.outputPath}` };
    }
    if (existingOutputs.has(item.outputPath) && collisionPolicy === "skip") {
      return { itemId: item.itemId, outcome: "skipped" as const, detail: `Skipped ${item.outputPath}` };
    }
    completedCount += 1;
    return { itemId: item.itemId, outcome: "completed" as const, detail: `Mock processed ${item.sourcePath}` };
  });
  return {
    batchId: "batch_mock_1",
    provenance: "mock-simulated-v1",
    completedCount,
    failedCount,
    results,
  };
}
