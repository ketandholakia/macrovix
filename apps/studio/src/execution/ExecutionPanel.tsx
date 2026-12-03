import React, { useState } from "react";
import type {
  BatchCollisionPolicy,
  BatchRunResult,
  DebugSessionStatus,
  ExecutionResult,
  RuntimeKind,
} from "../../../../packages/protocol/src/execution.generated";
import {
  batchRun as invokeBatchRun,
  debugSessionStart as invokeDebugStart,
  debugSessionStep as invokeDebugStep,
  executionRun as invokeExecutionRun,
} from "../bridge";
import {
  RUNTIME_CATALOG,
  createInitialExecutionState,
  runMockBatchClient,
  runMockExecution,
  startMockDebugSession,
  stepMockDebugSession,
} from "./model";

export interface ExecutionPanelProps {
  projectId?: string | undefined;
  onNavigateSource?: ((sourcePath: string, line: number) => void) | undefined;
}

export function ExecutionPanel({ projectId, onNavigateSource }: ExecutionPanelProps): React.JSX.Element {
  const [tab, setTab] = useState<"run" | "debug" | "batch">("run");
  const [runtime, setRuntime] = useState<RuntimeKind>("mock");
  const [entryPoint, setEntryPoint] = useState<string>("Main.Run");
  const [externalConfirmed, setExternalConfirmed] = useState<boolean>(false);
  const [execState, setExecState] = useState(() => createInitialExecutionState());
  const [debugStatus, setDebugStatus] = useState<DebugSessionStatus | null>(null);
  const [collisionPolicy, setCollisionPolicy] = useState<BatchCollisionPolicy>("fail");
  const [batchResult, setBatchResult] = useState<BatchRunResult | null>(null);
  const [backendError, setBackendError] = useState<string>("");

  const selectedDescriptor = RUNTIME_CATALOG.find((r) => r.kind === runtime);
  const isRestrictedExternal = runtime === "dotnet" || runtime === "javascript";
  const latestRun = execState.history[0];

  async function handleRun() {
    setBackendError("");
    if (isRestrictedExternal && !externalConfirmed) {
      setBackendError("Explicit execution-specific confirmation is required before external worker dispatch.");
      return;
    }
    if (projectId) {
      try {
        const res = (await invokeExecutionRun({
          schemaVersion: 1,
          executionId: `exec_${Date.now()}`,
          projectId,
          sessionId: "studio-session",
          runtime,
          entryPoint,
          timeoutMs: 5000,
          permissionProfileId: "prof_mock",
          argumentsSummary: "{}",
          operatorConfirmed: true,
        })) as ExecutionResult;
        setExecState((s) => ({
          ...s,
          recoveryBlocked: res.recoveryRequired,
          history: [res, ...s.history].slice(0, 128),
        }));
      } catch (err) {
        setBackendError(String(err));
      }
      return;
    }
    setExecState((s) => runMockExecution(s, runtime, entryPoint).nextState);
  }

  async function handleDebugStart() {
    setBackendError("");
    if (projectId) {
      try {
        const res = (await invokeDebugStart({
          sessionId: `dbg_${Date.now()}`,
          projectId,
          runtime,
          entryPoint,
          breakpoints: [{ id: "bp1", sourcePath: "src/Main.bas", line: 10, verified: true }],
        })) as DebugSessionStatus;
        setDebugStatus(res);
      } catch (err) {
        setBackendError(String(err));
      }
      return;
    }
    setDebugStatus(startMockDebugSession(runtime, entryPoint, []));
  }

  async function handleDebugStep(action: "stepOver" | "stepInto" | "stepOut" | "continue" | "pause" | "terminate" | "setBreakpoints") {
    if (!debugStatus) return;
    setBackendError("");
    if (projectId) {
      try {
        const payload: Record<string, unknown> = {
          sessionId: debugStatus.sessionId,
          projectId,
          action,
          frameId: debugStatus.frames[0]?.id ?? 0,
        };
        if (action === "setBreakpoints") {
          payload.breakpoints = [{ id: "bp_ui", sourcePath: "src/Main.bas", line: 15, verified: true }];
        }
        const res = (await invokeDebugStep(payload)) as DebugSessionStatus;
        setDebugStatus(res);
      } catch (err) {
        setBackendError(String(err));
      }
      return;
    }
    if (action === "stepOver" || action === "continue" || action === "terminate") {
      setDebugStatus(stepMockDebugSession(debugStatus, action));
    }
  }

  async function handleBatchRun() {
    setBackendError("");
    if (projectId) {
      try {
        const res = (await invokeBatchRun({
          batchId: `batch_${Date.now()}`,
          projectId,
          runtime,
          collisionPolicy,
          items: [
            { itemId: "item_1", sourcePath: "src/Main.bas", outputPath: "dist/Main.out" },
            { itemId: "item_2", sourcePath: "src/Helper.bas", outputPath: "dist/Helper.out" },
          ],
          existingOutputs: ["dist/Main.out"],
          operatorConfirmed: true,
        })) as BatchRunResult;
        setBatchResult(res);
      } catch (err) {
        setBackendError(String(err));
      }
      return;
    }
    setBatchResult(
      runMockBatchClient(
        collisionPolicy,
        new Set(["dist/Main.out"]),
        [
          { itemId: "item_1", sourcePath: "src/Main.bas", outputPath: "dist/Main.out" },
          { itemId: "item_2", sourcePath: "src/Helper.bas", outputPath: "dist/Helper.out" },
        ],
      ),
    );
  }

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
      {backendError && <p role="alert">{backendError}</p>}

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
          {isRestrictedExternal && (
            <div role="note" className="external-runtime-disclosure">
              <p><strong>Restricted external runtime — qualified synthetic workers only.</strong></p>
              <p>
                Runtime: <code>{runtime === "dotnet" ? ".NET 10.0.15" : "Node v26.13.1"}</code> |
                Artifact: <code>{runtime === "dotnet" ? "MacroVix.SyntheticWorker.dll" : "synthetic-node-worker.mjs"}</code>
              </p>
              <p>Artifact SHA-256: <code>{selectedDescriptor?.provenance}</code></p>
              <p>
                Dependency Manifest: <code>{runtime === "dotnet" ? "runtimeconfig.json + deps.json (locked)" : "Node built-ins only (no external deps)"}</code>
              </p>
              <p>
                Workspace: <code>studio-local</code> | Project: <code>{projectId ?? "(none)"}</code> |
                Context: <code>prof_mock</code> | Consent Expiry: <code>60s single-use</code> |
                Args: <code>{"{}"}</code>
              </p>
              <p role="alert">
                <strong>Warning:</strong> Windows Job Object containment manages process lifecycle only and is <strong>not</strong> a security sandbox.
              </p>
              <label>
                <input
                  type="checkbox"
                  checked={externalConfirmed}
                  onChange={(e) => setExternalConfirmed(e.currentTarget.checked)}
                />
                Confirm single-use execution of this reviewed synthetic worker
              </label>
            </div>
          )}
          <label>Entry Point
            <input type="text" value={entryPoint} onChange={(e) => setEntryPoint(e.currentTarget.value)} />
          </label>
          <button
            type="button"
            disabled={isRestrictedExternal && !externalConfirmed}
            onClick={() => void handleRun()}
          >
            {isRestrictedExternal ? "Execute (Restricted External)" : "Execute (Mock)"}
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
          <p><strong>Simulated Debugging (Mock Only)</strong> — VBA programmatic debugging unsupported.</p>
          <button type="button" onClick={() => void handleDebugStart()}>
            Start Mock Debug
          </button>
          {debugStatus && (
            <div>
              <p>Debug State: <strong>{debugStatus.state}</strong> ({debugStatus.provenance})</p>
              <p>{debugStatus.message}</p>
              <button type="button" onClick={() => void handleDebugStep("stepOver")}>Step Over</button>
              <button type="button" onClick={() => void handleDebugStep("stepInto")}>Step Into</button>
              <button type="button" onClick={() => void handleDebugStep("stepOut")}>Step Out</button>
              <button type="button" onClick={() => void handleDebugStep("continue")}>Continue</button>
              <button type="button" onClick={() => void handleDebugStep("pause")}>Pause</button>
              <button type="button" onClick={() => void handleDebugStep("setBreakpoints")}>Set Breakpoint</button>
              <button type="button" onClick={() => void handleDebugStep("terminate")}>Terminate</button>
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
          <button type="button" onClick={() => void handleBatchRun()}>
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
