import React, { useState } from "react";
import type {
  RecordedAction,
  WorkflowNodeKind,
  WorkflowSimulateResult,
  WorkflowValidateResult,
} from "../../../../packages/protocol/src/visual.generated";
import { invokeWorkflowSimulate, invokeWorkflowValidate } from "../visual-api";
import {
  NODE_CATALOG,
  addWorkflowEdge,
  addWorkflowNode,
  createEmptyWorkflow,
  createHistory,
  deleteWorkflowNodes,
  getNodeSpec,
  hasCycle,
  normalizeRecordedActionsMock,
  pushHistory,
  redoHistory,
  simulateWorkflowMock,
  undoHistory,
  updateWorkflowNodeConfig,
  type RecordedActionInput,
  type WorkflowDocument,
} from "./model";

export interface WorkflowDesignerPanelProps {
  projectId?: string | undefined;
  onSaveJson?: ((relativePath: string, content: string) => Promise<void> | void) | undefined;
}

export function WorkflowDesignerPanel({ projectId, onSaveJson }: WorkflowDesignerPanelProps): React.JSX.Element {
  const [history, setHistory] = useState(() => createHistory<WorkflowDocument>(createEmptyWorkflow()));
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>("n_1");
  const [pendingFrom, setPendingFrom] = useState<{ nodeId: string; port: string } | null>(null);
  const [edgeError, setEdgeError] = useState<string | null>(null);
  const [simResult, setSimResult] = useState<WorkflowSimulateResult | null>(null);
  const [valResult, setValResult] = useState<WorkflowValidateResult | null>(null);
  const [recordedInputs, setRecordedInputs] = useState<RecordedActionInput[]>([]);
  const [recordedLog, setRecordedLog] = useState<RecordedAction[]>([]);
  const [savePath, setSavePath] = useState<string>("workflows/main.workflow.json");

  const doc = history.present;
  const selectedNode = doc.nodes.find((n) => n.id === selectedNodeId);

  function commit(next: WorkflowDocument): void {
    setHistory((prev) => pushHistory(prev, next));
    setEdgeError(null);
  }

  function handleAddNode(kind: WorkflowNodeKind): void {
    const res = addWorkflowNode(doc, kind, { x: 60 + (doc.nodes.length % 4) * 140, y: 60 + Math.floor(doc.nodes.length / 4) * 90 });
    if (!res) return;
    commit(res.doc);
    setSelectedNodeId(res.nodeId);
  }

  function handleConnect(toNodeId: string, toPort: string): void {
    if (!pendingFrom) return;
    const res = addWorkflowEdge(doc, pendingFrom.nodeId, pendingFrom.port, toNodeId, toPort);
    setPendingFrom(null);
    if (res.error) {
      setEdgeError(res.error);
      return;
    }
    commit(res.doc);
  }

  function handleRecordMock(actionType: string, targetKind: string): void {
    const nextInputs: RecordedActionInput[] = [
      ...recordedInputs,
      { id: `act_${recordedInputs.length + 1}`, actionType, targetKind },
    ];
    setRecordedInputs(nextInputs);
    const normalized = normalizeRecordedActionsMock(nextInputs);
    setRecordedLog(normalized.records);
    commit(normalized.workflow);
  }

  async function handleSimulate(): Promise<void> {
    setEdgeError(null);
    const jsonText = JSON.stringify(doc, null, 2);
    if (projectId) {
      try {
        const res = await invokeWorkflowSimulate({
          projectId,
          relativePath: savePath,
          content: jsonText,
          maxSteps: 10000,
        });
        setSimResult(res);
        return;
      } catch (err) {
        setEdgeError(err instanceof Error ? err.message : String(err));
        return;
      }
    }
    setSimResult(simulateWorkflowMock(doc));
  }

  async function handleValidateAndSave(): Promise<void> {
    if (!onSaveJson) return;
    setEdgeError(null);
    const jsonText = JSON.stringify(doc, null, 2);
    if (projectId) {
      try {
        const res = await invokeWorkflowValidate({
          projectId,
          relativePath: savePath,
          content: jsonText,
        });
        setValResult(res);
        if (!res.valid) {
          setEdgeError("Save refused: Rust Workflow IR validation failed.");
          return;
        }
      } catch (err) {
        setEdgeError(err instanceof Error ? err.message : String(err));
        return;
      }
    }
    await onSaveJson(savePath, jsonText);
  }

  return (
    <div className="sidebar-section" aria-label="Visual Workflow Designer">
      <h3>Workflow Designer</h3>
      <div className="explorer-actions">
        <button type="button" disabled={history.past.length === 0} onClick={() => setHistory((h) => undoHistory(h))}>Undo</button>
        <button type="button" disabled={history.future.length === 0} onClick={() => setHistory((h) => redoHistory(h))}>Redo</button>
        <button type="button" onClick={() => void handleSimulate()}>Simulate (Mock)</button>
        {selectedNodeId && (
          <button type="button" onClick={() => { commit(deleteWorkflowNodes(doc, [selectedNodeId])); setSelectedNodeId(null); }}>
            Delete Node
          </button>
        )}
      </div>

      <div>
        <strong>Nodes:</strong>{" "}
        {NODE_CATALOG.map((spec) => (
          <button key={spec.kind} type="button" onClick={() => handleAddNode(spec.kind)}>
            +{spec.label}
          </button>
        ))}
      </div>

      {edgeError && <p role="alert">{edgeError}</p>}
      {hasCycle(doc) && <p role="alert">Cycle detected in workflow graph.</p>}

      <div aria-label="Workflow Graph">
        <ul>
          {doc.nodes.map((node) => (
            <li key={node.id}>
              <button type="button" onClick={() => setSelectedNodeId(node.id)}>
                {node.id}: {node.label ?? node.type} ({node.type})
              </button>
              {node.type !== "trigger" && (
                <button type="button" onClick={() => handleConnect(node.id, "in")}>
                  {pendingFrom ? "Connect -> in" : "in"}
                </button>
              )}
              {(getNodeSpec(node.type)?.outputs ?? []).map((port) => (
                <button key={port.name} type="button" onClick={() => setPendingFrom({ nodeId: node.id, port: port.name })}>
                  {port.name} →
                </button>
              ))}
            </li>
          ))}
        </ul>
        <strong>Edges ({doc.edges.length}):</strong>
        <ul>
          {doc.edges.map((e, idx) => (
            <li key={e.id ?? idx}>{e.from}.{e.fromPort} → {e.to}.{e.toPort}</li>
          ))}
        </ul>
      </div>

      {selectedNode && (
        <div>
          <h4>Node Inspector: {selectedNode.id}</h4>
          <label>Label
            <input type="text" value={selectedNode.label ?? ""}
              onChange={(e) => commit(updateWorkflowNodeConfig(doc, selectedNode.id, {}, e.currentTarget.value))} />
          </label>
          {selectedNode.type === "loop" && (
            <label>Max Iterations (1..1000)
              <input type="number" min={1} max={1000} value={Number(selectedNode.config.maxIterations ?? 1)}
                onChange={(e) => commit(updateWorkflowNodeConfig(doc, selectedNode.id, { maxIterations: Number(e.currentTarget.value) }))} />
            </label>
          )}
          {selectedNode.type === "script" && (
            <p>Script nodes are disabled in offline simulation.</p>
          )}
        </div>
      )}

      <div>
        <h4>Typed Action Recorder (Mock)</h4>
        <button type="button" onClick={() => handleRecordMock("document.inspectActive", "document")}>+Inspect Doc</button>
        <button type="button" onClick={() => handleRecordMock("shape.createRectangle", "shape")}>+Create Rect</button>
        <button type="button" onClick={() => handleRecordMock("mouse.rawClick", "screen")}>+Unsupported Action</button>
        <ul>
          {recordedLog.map((r) => (
            <li key={r.id}>[{r.provenance}/{r.status}] {r.summary}</li>
          ))}
        </ul>
      </div>

      {simResult && (
        <div>
          <h4>Simulation Trace ({simResult.mode} — {simResult.status}, {simResult.stepsExecuted} steps)</h4>
          <ul>
            {simResult.traces.map((t) => (
              <li key={t.step}>#{t.step} {t.nodeId} ({t.nodeType}): {t.outcome} — {t.outputSummary}</li>
            ))}
          </ul>
        </div>
      )}

      {onSaveJson && (
        <div>
          <input aria-label="Workflow save path" value={savePath} onChange={(e) => setSavePath(e.currentTarget.value)} />
          <button type="button" onClick={() => void handleValidateAndSave()}>
            Save Workflow IR
          </button>
          {valResult && (
            <p>
              Validation: {valResult.valid ? "VALID" : "INVALID"} ({valResult.nodeCount} nodes, {valResult.edgeCount} edges)
            </p>
          )}
        </div>
      )}
    </div>
  );
}
