import React, { useState } from "react";
import type {
  BatchCollisionPolicy,
  BatchRunResult,
  DebugSessionStatus,
  RuntimeKind,
} from "../../../../packages/protocol/src/execution.generated";
import {
  RUNTIME_CATALOG,
  createInitialExecutionState,
  runMockBatchClient,
  runMockExecution,
  startMockDebugSession,
  stepMockDebugSession,
} from "./model";

export interface ExecutionPanelProps {
  onNavigateSource?: ((sourcePath: string, line: number) => void) | undefined;
}

export function ExecutionPanel({ onNavigateSource }: ExecutionPanelProps): React.JSX.Element {
  const [tab, setTab] = useState<"run" | "debug" | "batch">("run");
  const [runtime, setRuntime] = useState<RuntimeKind>("mock");
  const [entryPoint, setEntryPoint] = useState<string>("Main.Run");
  const [execState, setExecState] = useState(() => createInitialExecutionState());
  const [debugStatus, setDebugStatus] = useState<DebugSessionStatus | null>(null);
  const [collisionPolicy, setCollisionPolicy] = useState<BatchCollisionPolicy>("fail");
  const [batchResult, setBatchResult] = useState<BatchRunResult | null>(null);

  const selectedDescriptor = RUNTIME_CATALOG.find((r) => r.kind === runtime);
  const latestRun = execState.history[0];

  return (
    <div className="sidebar-section" aria-label="Execution and Debugging">
      <h3>Run &amp; Debug (Mock / Offline)</h3>
      <div className="explorer-actions">
        <button type="button" onClick={() => setTab("run")}>Run</button>
        <button type="button" onClick={() => setTab("debug")}>Debug</button>
        <button type="button" onClick={() => setTab("batch")}>Batch</button>
      </div>

      <label>Runtime
        <select value={runtime} onChange={(e) => setRuntime(e.currentTarget.value as RuntimeKind)}>
          {RUNTIME_CATALOG.map((r) => (
            <option key={r.id} value={r.kind}>{r.displayName}</option>
          ))}
        </select>
      </label>
      <p>Capability: <strong>{selectedDescriptor?.capabilityState}</strong> ({selectedDescriptor?.provenance})</p>

      {execState.recoveryBlocked && (
        <div role="alert">
          <strong>Recovery required:</strong> Previous run ended in <code>UNKNOWN</code>.
          <button type="button" onClick={() => setExecState((s) => ({ ...s, recoveryBlocked: false }))}>
            Reconcile Recovery
          </button>
        </div>
      )}

      {tab === "run" && (
        <div>
          <label>Entry Point
            <input type="text" value={entryPoint} onChange={(e) => setEntryPoint(e.currentTarget.value)} />
          </label>
          <button type="button" onClick={() => setExecState((s) => runMockExecution(s, runtime, entryPoint).nextState)}>
            Execute (Mock)
          </button>
          {latestRun && (
            <div>
              <p>State: <strong>{latestRun.lifecycle}</strong> | RPC: <strong>{latestRun.rpcOutcome}</strong></p>
              {latestRun.errorMessage && <p role="alert">{latestRun.errorMessage}</p>}
              <ul>
                {latestRun.logs.map((l) => <li key={l.sequence}>{l.text}</li>)}
              </ul>
              {latestRun.diagnostics.map((d) => (
                <button key={d.sequence} type="button" onClick={() => onNavigateSource?.(d.sourcePath, d.line)}>
                  [{d.level}] {d.sourcePath}:{d.line} — {d.message}
                </button>
              ))}
            </div>
          )}
        </div>
      )}

      {tab === "debug" && (
        <div>
          <button type="button" onClick={() => setDebugStatus(startMockDebugSession(runtime, entryPoint, []))}>
            Start Mock Debug
          </button>
          {debugStatus && (
            <div>
              <p>Debug State: <strong>{debugStatus.state}</strong> ({debugStatus.provenance})</p>
              <p>{debugStatus.message}</p>
              <button type="button" onClick={() => setDebugStatus((d) => d && stepMockDebugSession(d, "stepOver"))}>Step Over</button>
              <button type="button" onClick={() => setDebugStatus((d) => d && stepMockDebugSession(d, "continue"))}>Continue</button>
              <button type="button" onClick={() => setDebugStatus((d) => d && stepMockDebugSession(d, "terminate"))}>Terminate</button>
              <ul>
                {debugStatus.frames.map((f) => (
                  <li key={f.id}>
                    <button type="button" onClick={() => onNavigateSource?.(f.sourcePath, f.line)}>
                      {f.name} ({f.sourcePath}:{f.line})
                    </button>
                  </li>
                ))}
              </ul>
              <ul>
                {debugStatus.variables.map((v) => <li key={v.name}>{v.name}: {v.typeName} = {v.valuePreview}</li>)}
              </ul>
            </div>
          )}
        </div>
      )}

      {tab === "batch" && (
        <div>
          <label>Collision Policy
            <select value={collisionPolicy} onChange={(e) => setCollisionPolicy(e.currentTarget.value as BatchCollisionPolicy)}>
              <option value="fail">Fail on collision</option>
              <option value="skip">Skip existing</option>
              <option value="overwriteWithApproval">Overwrite (with approval)</option>
            </select>
          </label>
          <button type="button" onClick={() => setBatchResult(
            runMockBatchClient(collisionPolicy, new Set(["dist/a.out"]), [
              { itemId: "item_1", sourcePath: "src/a.bas", outputPath: "dist/a.out" },
              { itemId: "item_2", sourcePath: "src/b.bas", outputPath: "dist/b.out" },
            ])
          )}>
            Run Mock Batch
          </button>
          {batchResult && (
            <div>
              <p>Completed: {batchResult.completedCount} | Failed: {batchResult.failedCount}</p>
              <ul>
                {batchResult.results.map((r) => <li key={r.itemId}>{r.itemId}: {r.outcome} — {r.detail}</li>)}
              </ul>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
