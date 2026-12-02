import type {
  RecordedAction,
  SimulationNodeTrace,
  WorkflowNodeKind,
  WorkflowPortType,
  WorkflowSimulateResult,
  WorkflowVariableType,
} from "../../../../packages/protocol/src/visual.generated";
import { createHistory, pushHistory, redoHistory, undoHistory, type UndoHistory } from "../form-designer/model";

export interface WorkflowPosition {
  x: number;
  y: number;
}

export interface WorkflowVariable {
  name: string;
  type: WorkflowVariableType;
  defaultValue?: string | number | boolean | null;
}

export interface WorkflowNode {
  id: string;
  type: WorkflowNodeKind;
  label?: string;
  position?: WorkflowPosition;
  config: Record<string, unknown>;
}

export interface WorkflowEdge {
  id?: string;
  from: string;
  fromPort: string;
  to: string;
  toPort: string;
}

export interface WorkflowDocument {
  schemaVersion: 1;
  id: string;
  name?: string;
  variables?: WorkflowVariable[];
  nodes: WorkflowNode[];
  edges: WorkflowEdge[];
}

export interface NodeSpec {
  kind: WorkflowNodeKind;
  label: string;
  inputs: readonly { name: string; type: WorkflowPortType }[];
  outputs: readonly { name: string; type: WorkflowPortType }[];
  defaultConfig: Record<string, unknown>;
  offlineSupported: boolean;
}

export const NODE_CATALOG: readonly NodeSpec[] = [
  { kind: "trigger", label: "Trigger", inputs: [], outputs: [{ name: "out", type: "flow" }], defaultConfig: { triggerKind: "manual" }, offlineSupported: true },
  { kind: "document", label: "Document", inputs: [{ name: "in", type: "flow" }], outputs: [{ name: "out", type: "flow" }, { name: "document", type: "documentRef" }], defaultConfig: { action: "inspectActive" }, offlineSupported: true },
  { kind: "selection", label: "Selection", inputs: [{ name: "in", type: "flow" }, { name: "document", type: "documentRef" }], outputs: [{ name: "out", type: "flow" }, { name: "selection", type: "selectionRef" }], defaultConfig: { action: "selectAll" }, offlineSupported: true },
  { kind: "shape", label: "Shape", inputs: [{ name: "in", type: "flow" }, { name: "selection", type: "selectionRef" }], outputs: [{ name: "out", type: "flow" }, { name: "shape", type: "shapeRef" }], defaultConfig: { action: "createRectangle", widthMm: 50, heightMm: 30 }, offlineSupported: true },
  { kind: "export", label: "Export", inputs: [{ name: "in", type: "flow" }, { name: "document", type: "documentRef" }], outputs: [{ name: "out", type: "flow" }], defaultConfig: { format: "PDF" }, offlineSupported: true },
  { kind: "condition", label: "Condition", inputs: [{ name: "in", type: "flow" }], outputs: [{ name: "true", type: "flow" }, { name: "false", type: "flow" }], defaultConfig: { expression: "selectionCount > 0" }, offlineSupported: true },
  { kind: "loop", label: "Loop (Bounded)", inputs: [{ name: "in", type: "flow" }], outputs: [{ name: "body", type: "flow" }, { name: "done", type: "flow" }], defaultConfig: { maxIterations: 3 }, offlineSupported: true },
  { kind: "subworkflow", label: "Subworkflow", inputs: [{ name: "in", type: "flow" }], outputs: [{ name: "out", type: "flow" }], defaultConfig: { workflowId: "" }, offlineSupported: true },
  { kind: "script", label: "Script (Disabled Offline)", inputs: [{ name: "in", type: "flow" }], outputs: [{ name: "out", type: "flow" }], defaultConfig: {}, offlineSupported: false },
];

export const MAX_WORKFLOW_NODES = 256;
export const MAX_WORKFLOW_EDGES = 512;
export const MAX_LOOP_ITERATIONS = 1000;
export const MAX_SIMULATION_STEPS = 10000;

export function getNodeSpec(kind: WorkflowNodeKind): NodeSpec | undefined {
  return NODE_CATALOG.find((n) => n.kind === kind);
}

export function createEmptyWorkflow(id = "wf_main", name = "Main Workflow"): WorkflowDocument {
  return {
    schemaVersion: 1,
    id,
    name,
    variables: [],
    nodes: [
      {
        id: "n_1",
        type: "trigger",
        label: "Manual Trigger",
        position: { x: 40, y: 80 },
        config: { triggerKind: "manual" },
      },
    ],
    edges: [],
  };
}

export function addWorkflowNode(
  doc: WorkflowDocument,
  kind: WorkflowNodeKind,
  position: WorkflowPosition,
): { doc: WorkflowDocument; nodeId: string } | null {
  if (doc.nodes.length >= MAX_WORKFLOW_NODES) return null;
  const spec = getNodeSpec(kind);
  if (!spec) return null;
  const ids = new Set(doc.nodes.map((n) => n.id));
  let seq = doc.nodes.length + 1;
  while (ids.has(`n_${seq}`)) seq += 1;
  const nodeId = `n_${seq}`;
  const node: WorkflowNode = {
    id: nodeId,
    type: kind,
    label: spec.label,
    position: { x: Math.round(position.x), y: Math.round(position.y) },
    config: { ...spec.defaultConfig },
  };
  return { doc: { ...doc, nodes: [...doc.nodes, node] }, nodeId };
}

export function updateWorkflowNodeConfig(
  doc: WorkflowDocument,
  nodeId: string,
  patch: Record<string, unknown>,
  label?: string,
): WorkflowDocument {
  return {
    ...doc,
    nodes: doc.nodes.map((n) =>
      n.id === nodeId
        ? { ...n, ...(label !== undefined ? { label } : {}), config: { ...n.config, ...patch } }
        : n,
    ),
  };
}

export function addWorkflowEdge(
  doc: WorkflowDocument,
  from: string,
  fromPort: string,
  to: string,
  toPort: string,
): { doc: WorkflowDocument; error?: string } {
  if (doc.edges.length >= MAX_WORKFLOW_EDGES) return { doc, error: "Edge limit reached (512)." };
  if (from === to) return { doc, error: "Self-loop edges are not allowed; use a Loop node." };
  const src = doc.nodes.find((n) => n.id === from);
  const dst = doc.nodes.find((n) => n.id === to);
  if (!src || !dst) return { doc, error: "Missing source or target node." };

  const srcPort = getNodeSpec(src.type)?.outputs.find((p) => p.name === fromPort);
  const dstPort = getNodeSpec(dst.type)?.inputs.find((p) => p.name === toPort);
  if (!srcPort || !dstPort) return { doc, error: "Invalid port reference." };
  if (srcPort.type !== dstPort.type && srcPort.type !== "any" && dstPort.type !== "any") {
    return { doc, error: `Incompatible port types (${srcPort.type} -> ${dstPort.type}).` };
  }

  const edgeIds = new Set(doc.edges.map((e) => e.id).filter(Boolean));
  let seq = doc.edges.length + 1;
  while (edgeIds.has(`e_${seq}`)) seq += 1;
  const candidate: WorkflowDocument = {
    ...doc,
    edges: [...doc.edges, { id: `e_${seq}`, from, fromPort, to, toPort }],
  };
  if (hasCycle(candidate)) {
    return { doc, error: "Cycle rejected; use an explicit bounded Loop node." };
  }
  return { doc: candidate };
}

export function deleteWorkflowNodes(doc: WorkflowDocument, nodeIds: readonly string[]): WorkflowDocument {
  const drop = new Set(nodeIds);
  return {
    ...doc,
    nodes: doc.nodes.filter((n) => !drop.has(n.id)),
    edges: doc.edges.filter((e) => !drop.has(e.from) && !drop.has(e.to)),
  };
}

export function hasCycle(doc: WorkflowDocument): boolean {
  const indegree = new Map<string, number>();
  const adj = new Map<string, string[]>();
  for (const n of doc.nodes) {
    indegree.set(n.id, 0);
    adj.set(n.id, []);
  }
  for (const e of doc.edges) {
    if (!adj.has(e.from) || !indegree.has(e.to)) continue;
    adj.get(e.from)!.push(e.to);
    indegree.set(e.to, (indegree.get(e.to) ?? 0) + 1);
  }
  const queue: string[] = [];
  for (const [id, deg] of indegree) {
    if (deg === 0) queue.push(id);
  }
  let visited = 0;
  while (queue.length > 0) {
    const u = queue.shift()!;
    visited += 1;
    for (const v of adj.get(u) ?? []) {
      const next = (indegree.get(v) ?? 0) - 1;
      indegree.set(v, next);
      if (next === 0) queue.push(v);
    }
  }
  return visited < doc.nodes.length;
}

export function simulateWorkflowMock(
  doc: WorkflowDocument,
  maxSteps = MAX_SIMULATION_STEPS,
): WorkflowSimulateResult {
  if (hasCycle(doc)) {
    return {
      mode: "mock-simulation",
      status: "failed",
      stepsExecuted: 0,
      truncated: false,
      traces: [],
      diagnostics: [{ code: "WF_CYCLE_DETECTED", severity: "error", targetId: doc.id, message: "Graph contains a cycle." }],
    };
  }
  const cap = Math.max(1, Math.min(MAX_SIMULATION_STEPS, maxSteps));
  const traces: SimulationNodeTrace[] = [];
  let stepsExecuted = 0;
  for (const node of doc.nodes) {
    const reps = node.type === "loop" ? Math.max(1, Math.min(MAX_LOOP_ITERATIONS, Number(node.config.maxIterations ?? 1))) : 1;
    for (let i = 0; i < reps; i += 1) {
      if (stepsExecuted >= cap) {
        return { mode: "mock-simulation", status: "stepLimitReached", stepsExecuted, truncated: false, traces, diagnostics: [] };
      }
      stepsExecuted += 1;
      if (node.type === "script") {
        traces.push({ step: stepsExecuted, nodeId: node.id, nodeType: node.type, outcome: "unsupported", inputSummary: "script", outputSummary: "disabled offline" });
        return { mode: "mock-simulation", status: "unsupported", stepsExecuted, truncated: false, traces, diagnostics: [] };
      }
      traces.push({
        step: stepsExecuted,
        nodeId: node.id,
        nodeType: node.type,
        outcome: "ok",
        inputSummary: node.type === "loop" ? `iter:${i + 1}/${reps}` : "mock-in",
        outputSummary: `mock-${node.type}-ok`,
      });
    }
  }
  return { mode: "mock-simulation", status: "completed", stepsExecuted, truncated: false, traces, diagnostics: [] };
}

export interface RecordedActionInput {
  id: string;
  actionType: string;
  targetKind: string;
}

export function normalizeRecordedActionsMock(
  actions: readonly RecordedActionInput[],
): { workflow: WorkflowDocument; records: RecordedAction[] } {
  let doc = createEmptyWorkflow("wf_recorded", "Recorded Workflow");
  let prevId = "n_1";
  const records: RecordedAction[] = [];
  const mapping: Record<string, WorkflowNodeKind> = {
    "document.inspectActive": "document",
    "selection.selectAll": "selection",
    "shape.createRectangle": "shape",
    "export.pdf": "export",
  };
  actions.forEach((act, idx) => {
    const kind = mapping[act.actionType];
    if (!kind) {
      records.push({
        id: act.id,
        actionType: act.actionType,
        targetKind: act.targetKind,
        summary: `Unsupported action: ${act.actionType}`,
        provenance: "mock",
        status: "unsupported",
      });
      return;
    }
    const added = addWorkflowNode(doc, kind, { x: 240 + idx * 200, y: 80 });
    if (added) {
      doc = added.doc;
      doc = addWorkflowEdge(doc, prevId, "out", added.nodeId, "in").doc;
      prevId = added.nodeId;
      records.push({
        id: act.id,
        actionType: act.actionType,
        targetKind: act.targetKind,
        summary: `${kind} (${act.targetKind})`,
        provenance: "mock",
        status: "supported",
      });
    }
  });
  return { workflow: doc, records };
}

export { createHistory, pushHistory, undoHistory, redoHistory, type UndoHistory };
