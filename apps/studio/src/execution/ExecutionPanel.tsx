import React, { useCallback, useEffect, useState } from "react";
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
  executionCancel as invokeExecutionCancel,
  executionRun as invokeExecutionRun,
  executionStatus as invokeExecutionStatus,
} from "../bridge";

interface AuthoritativeExecutionPreview {
  previewId: string;
  previewDigest: string;
  actor: string;
  workspaceId: string;
  projectId: string;
  executionId: string;
  runtime: string;
  executionMode: string;
  executablePath: string;
  executableSha256: string;
  artifactPath: string;
  artifactSha256: string;
  sourceRevision: string;
  dependencyManifestSha256: string;
  dependencyPaths: string[];
  canonicalArguments: string;
  executionContextId: string;
  workingDirectory: string;
  timeoutMs: number;
  issuedAtEpochMs: number;
  consentExpiresAtEpochMs: number;
}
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
  const [tab, setTab] = useState<"run" | "build" | "debug" | "batch">("run");
  const [buildSources, setBuildSources] = useState<string>("src/Program.cs");
  const [buildConfirmed, setBuildConfirmed] = useState<boolean>(false);
  const [runtime, setRuntime] = useState<RuntimeKind>("mock");
  const [entryPoint, setEntryPoint] = useState<string>("Main.Run");
  const [argumentsSummary, setArgumentsSummary] = useState<string>("[]");
  const [timeoutMs, setTimeoutMs] = useState<number>(5000);
  const [externalConfirmed, setExternalConfirmed] = useState<boolean>(false);
  const [authoritativePreview, setAuthoritativePreview] =
    useState<AuthoritativeExecutionPreview | null>(null);
  const [previewLoading, setPreviewLoading] = useState<boolean>(false);
  const [activeExecutionId, setActiveExecutionId] = useState<string | null>(null);
  const [execState, setExecState] = useState(() => createInitialExecutionState());
  const [debugStatus, setDebugStatus] = useState<DebugSessionStatus | null>(null);
  const [collisionPolicy, setCollisionPolicy] = useState<BatchCollisionPolicy>("fail");
  const [batchResult, setBatchResult] = useState<BatchRunResult | null>(null);
  const [backendError, setBackendError] = useState<string>("");

  const selectedDescriptor = RUNTIME_CATALOG.find((r) => r.kind === runtime);
  const isRestrictedExternal =
    runtime === "dotnet" || runtime === "javascript" || runtime === "python";
  const latestRun = execState.history[0];

  const refreshAuthoritativePreview = useCallback(async () => {
    setExternalConfirmed(false);
    setAuthoritativePreview(null);
    if (!isRestrictedExternal || !projectId) {
      return;
    }
    setPreviewLoading(true);
    setBackendError("");
    try {
      const status = (await invokeExecutionStatus(projectId, {
        schemaVersion: 1,
        executionId: `exec_${Date.now()}`,
        projectId,
        sessionId: "studio-session",
        runtime,
        entryPoint,
        timeoutMs,
        permissionProfileId: "prof_mock",
        argumentsSummary,
      })) as { preview?: AuthoritativeExecutionPreview };
      setAuthoritativePreview(status.preview ?? null);
    } catch (err) {
      setBackendError(String(err));
    } finally {
      setPreviewLoading(false);
    }
  }, [argumentsSummary, entryPoint, isRestrictedExternal, projectId, runtime, timeoutMs]);

  useEffect(() => {
    void refreshAuthoritativePreview();
  }, [refreshAuthoritativePreview]);

  async function handleRun() {
    setBackendError("");
    if (isRestrictedExternal && !externalConfirmed) {
      setBackendError("Explicit execution-specific confirmation is required before external worker dispatch.");
      return;
    }
    if (isRestrictedExternal && projectId && !authoritativePreview) {
      setBackendError("Backend authoritative execution preview must be loaded before dispatch.");
      return;
    }
    if (projectId) {
      const execId = authoritativePreview?.executionId ?? `exec_${Date.now()}`;
      setActiveExecutionId(execId);
      try {
        const res = (await invokeExecutionRun({
          schemaVersion: 1,
          executionId: execId,
          projectId,
          sessionId: "studio-session",
          runtime,
          entryPoint,
          timeoutMs: authoritativePreview?.timeoutMs ?? timeoutMs,
          permissionProfileId: authoritativePreview?.executionContextId ?? "prof_mock",
          argumentsSummary: authoritativePreview?.canonicalArguments ?? argumentsSummary,
          operatorConfirmed: true,
          ...(authoritativePreview
            ? {
                approvedPreviewId: authoritativePreview.previewId,
                approvedPreviewDigest: authoritativePreview.previewDigest,
              }
            : {}),
        })) as ExecutionResult;
        setExternalConfirmed(false);
        setAuthoritativePreview(null);
        setExecState((s) => ({
          ...s,
          recoveryBlocked: res.recoveryRequired,
          history: [res, ...s.history].slice(0, 128),
        }));
      } catch (err) {
        setBackendError(String(err));
      } finally {
        setActiveExecutionId(null);
      }
      return;
    }
    setExecState((s) => runMockExecution(s, runtime, entryPoint).nextState);
  }

  async function handleCancelActive() {
    if (!activeExecutionId) return;
    try {
      await invokeExecutionCancel({
        executionId: activeExecutionId,
        sessionId: "studio-session",
      });
    } catch (err) {
      setBackendError(String(err));
    }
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
        <button type="button" onClick={() => setTab("build")}>Build</button>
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

      {tab === "build" && (
        <div aria-label="C# Workspace Build (Stage F1)">
          <div role="note" className="external-runtime-disclosure">
            <p><strong>Controlled C# Build — Stage F1 (<code>build_workspace</code> grant)</strong></p>
            <p>Target Framework: <code>net10.0</code> (Console Exe, <code>--no-restore</code>, isolated MSBuild)</p>
            <p>Generated Project Disclosure: <code>&lt;Project Sdk=&quot;Microsoft.NET.Sdk&quot;&gt;</code> with explicit <code>&lt;Compile Include=&quot;...&quot; /&gt;</code> only.</p>
          </div>
          <label>C# Source Files (comma-separated)
            <input type="text" value={buildSources} onChange={(e) => setBuildSources(e.currentTarget.value)} />
          </label>
          <label>
            <input type="checkbox" checked={buildConfirmed} onChange={(e) => setBuildConfirmed(e.currentTarget.checked)} />
            Confirm single-use build preview (separate from execution authorization)
          </label>
          <div className="explorer-actions">
            <button
              type="button"
              disabled={!projectId || !buildConfirmed}
              onClick={async () => {
                setBackendError("");
                try {
                  const inv = (window as unknown as { __TAURI_INTERNALS__?: { invoke: (c: string, a: unknown) => Promise<unknown> } }).__TAURI_INTERNALS__?.invoke;
                  if (!inv || !projectId) return;
                  const bid = `build_${Date.now()}`;
                  const prev = (await inv("build_workspace_preview", {
                    request: {
                      projectId,
                      buildId: bid,
                      assemblyName: "WorkspaceApp",
                      targetFramework: "net10.0",
                      sourceRelPaths: buildSources.split(",").map((s) => s.trim()).filter(Boolean),
                      timeoutMs: 20000,
                    },
                  })) as { previewId: string };
                  const res = (await inv("build_workspace_run", {
                    request: {
                      projectId,
                      buildId: bid,
                      previewId: prev.previewId,
                      operatorConfirmed: true,
                    },
                  })) as { lifecycle: string; outputManifest?: { dllPath: string; dllSha256: string } };
                  if (res.outputManifest?.dllPath) {
                    setEntryPoint(res.outputManifest.dllPath);
                  }
                } catch (err) {
                  setBackendError(String(err));
                }
              }}
            >
              Build (Controlled C#)
            </button>
            <button type="button" onClick={() => { setRuntime("dotnet"); setTab("run"); }}>
              Prepare Execution (execute_runtime)
            </button>
          </div>
          <p>Post-build execution requires separate <code>execute_runtime</code> approval.</p>
        </div>
      )}

      {tab === "run" && (
        <div>
          {isRestrictedExternal && (
            <div role="note" className="external-runtime-disclosure">
              <p><strong>Restricted external runtime — backend authoritative preview.</strong></p>
              {previewLoading && <p>Loading authoritative backend preview...</p>}
              {authoritativePreview ? (
                <>
                  <p>
                    Mode:{" "}
                    <strong>
                      {authoritativePreview.executionMode === "workspaceNodeJs"
                        ? "Workspace JavaScript (.mjs closure)"
                        : authoritativePreview.executionMode === "workspacePrebuiltDotNet"
                          ? "Workspace Prebuilt .NET (.dll closure)"
                          : authoritativePreview.executionMode === "workspacePython"
                            ? "Workspace Python (.py closure)"
                            : "Synthetic Worker (allowlisted)"}
                    </strong>{" "}
                    | Preview ID: <code>{authoritativePreview.previewId}</code>
                  </p>
                  <p>
                    Actor: <code>{authoritativePreview.actor}</code> | Workspace:{" "}
                    <code>{authoritativePreview.workspaceId}</code> | Project:{" "}
                    <code>{authoritativePreview.projectId}</code>
                  </p>
                  <p>
                    Runtime: <code>{authoritativePreview.runtime}</code> | Executable:{" "}
                    <code>{authoritativePreview.executablePath}</code>
                  </p>
                  <p>Executable SHA-256: <code>{authoritativePreview.executableSha256}</code></p>
                  <p>
                    Artifact: <code>{authoritativePreview.artifactPath}</code> | Source Revision:{" "}
                    <code>{authoritativePreview.sourceRevision}</code>
                  </p>
                  <p>Artifact SHA-256: <code>{authoritativePreview.artifactSha256}</code></p>
                  <p>
                    Dependency Manifest SHA-256:{" "}
                    <code>{authoritativePreview.dependencyManifestSha256}</code>
                  </p>
                  <p>
                    Dependencies:{" "}
                    <code>
                      {authoritativePreview.dependencyPaths.length > 0
                        ? authoritativePreview.dependencyPaths.join(", ")
                        : "(none)"}
                    </code>
                  </p>
                  <p>
                    Working Directory: <code>{authoritativePreview.workingDirectory}</code> |
                    Timeout: <code>{authoritativePreview.timeoutMs}ms</code>
                  </p>
                  <p>
                    Context: <code>{authoritativePreview.executionContextId}</code> | Args:{" "}
                    <code>{authoritativePreview.canonicalArguments}</code> | Expires:{" "}
                    <code>{new Date(authoritativePreview.consentExpiresAtEpochMs).toISOString()}</code>
                  </p>
                  <p>Preview Digest: <code>{authoritativePreview.previewDigest}</code></p>
                </>
              ) : (
                <p>
                  Preview unavailable{projectId ? " — refresh or check execute_runtime grant." : " (offline mock mode)."}
                </p>
              )}
              <button type="button" onClick={() => void refreshAuthoritativePreview()}>
                Refresh Authoritative Preview
              </button>
              <p role="alert">
                <strong>Warning:</strong> Approved scripts run with the operator account&apos;s
                accessible filesystem and network privileges. Windows Job Object containment manages
                process lifecycle only and is <strong>not</strong> an OS sandbox.
              </p>
              <label>
                <input
                  type="checkbox"
                  disabled={Boolean(projectId) && !authoritativePreview}
                  checked={externalConfirmed}
                  onChange={(e) => setExternalConfirmed(e.currentTarget.checked)}
                />
                Confirm single-use execution of this backend-verified preview
              </label>
            </div>
          )}
          <label>Entry Point / Workspace .mjs Path
            <input type="text" value={entryPoint} onChange={(e) => setEntryPoint(e.currentTarget.value)} />
          </label>
          <label>Canonical Arguments (JSON array)
            <input type="text" value={argumentsSummary} onChange={(e) => setArgumentsSummary(e.currentTarget.value)} />
          </label>
          <label>Timeout (ms)
            <input
              type="number"
              min={1}
              max={30000}
              value={timeoutMs}
              onChange={(e) => setTimeoutMs(Math.max(1, Math.min(30000, Number(e.currentTarget.value) || 5000)))}
            />
          </label>
          <button
            type="button"
            disabled={isRestrictedExternal && (!externalConfirmed || (Boolean(projectId) && !authoritativePreview))}
            onClick={() => void handleRun()}
          >
            {isRestrictedExternal ? "Execute (Restricted External)" : "Execute (Mock)"}
          </button>
          {activeExecutionId && (
            <button type="button" onClick={() => void handleCancelActive()}>
              Cancel Active Run
            </button>
          )}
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
          <div role="note" className="external-runtime-disclosure">
            <p><strong>External Debugging — netcoredbg 3.2.0-1092 (<code>debug_external</code> grant)</strong></p>
            <p>Adapter SHA-256: <code>23FC802866A03C5AA02484937D61ECBCCF0CA731718D1840B0871F153340A823</code> (<strong>Unsigned upstream binary</strong>; <code>debugpy</code> disabled).</p>
            <p>Unsupported capabilities: <code>evaluate</code>, <code>setVariable</code>, <code>attach</code>, arbitrary DAP.</p>
          </div>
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
