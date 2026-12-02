import { describe, expect, it } from "vitest";
import {
  alignControls,
  createEmptyForm,
  createHistory,
  deleteControls,
  duplicateControls,
  insertControl,
  moveControls,
  pushHistory,
  redoHistory,
  reorderZOrder,
  resetControlProperty,
  resizeControl,
  undoHistory,
  updateControlEvent,
  updateControlProperty,
  updateControlTabIndex,
} from "./form-designer/model";
import {
  addWorkflowEdge,
  addWorkflowNode,
  createEmptyWorkflow,
  hasCycle,
  normalizeRecordedActionsMock,
  simulateWorkflowMock,
} from "./workflow-designer/model";

describe("Form Designer model (T4-03..T4-05)", () => {
  it("inserts, moves with grid snap, resizes, aligns, duplicates, and undoes/redoes", () => {
    let history = createHistory(createEmptyForm());
    const ins1 = insertControl(history.present, "button", { x: 10, y: 12 });
    expect(ins1).not.toBeNull();
    history = pushHistory(history, ins1!.doc);

    const ins2 = insertControl(history.present, "label", { x: 55, y: 40 });
    expect(ins2).not.toBeNull();
    history = pushHistory(history, ins2!.doc);

    const moved = moveControls(history.present, [ins1!.insertedId], 5, 5, 8);
    expect(moved.controls[0]!.bounds.x).toBe(16);
    expect(moved.controls[0]!.bounds.y).toBe(16);

    const resized = resizeControl(moved, ins1!.insertedId, { x: 16, y: 16, width: 133, height: 31 }, 8);
    expect(resized.controls[0]!.bounds.width).toBe(136);
    expect(resized.controls[0]!.bounds.height).toBe(32);

    const aligned = alignControls(resized, [ins1!.insertedId, ins2!.insertedId], "left");
    expect(aligned.controls[1]!.bounds.x).toBe(16);

    const dup = duplicateControls(aligned, [ins1!.insertedId]);
    expect(dup.doc.controls.length).toBe(3);

    history = pushHistory(history, dup.doc);
    const undone = undoHistory(history);
    expect(undone.present.controls.length).toBe(2);
    const redone = redoHistory(undone);
    expect(redone.present.controls.length).toBe(3);

    const deleted = deleteControls(redone.present, [ins2!.insertedId]);
    expect(deleted.controls.length).toBe(2);
  });

  it("updates properties, resets defaults, reorders z-order, updates tabIndex and event bindings", () => {
    const ins1 = insertControl(createEmptyForm(), "button", { x: 10, y: 10 })!;
    const ins2 = insertControl(ins1.doc, "textInput", { x: 10, y: 50 })!;
    let doc = updateControlProperty(ins2.doc, [ins1.insertedId, ins2.insertedId], "text", "Shared");
    expect(doc.controls[0]!.properties.text).toBe("Shared");
    expect(doc.controls[1]!.properties.text).toBe("Shared");

    doc = resetControlProperty(doc, [ins1.insertedId], "text");
    expect(doc.controls[0]!.properties.text).toBe("Button");

    doc = updateControlTabIndex(doc, ins1.insertedId, 5);
    expect(doc.controls[0]!.tabIndex).toBe(5);

    doc = updateControlEvent(doc, ins1.insertedId, "onClick", "vba:Main.Run");
    expect(doc.controls[0]!.events.onClick).toBe("vba:Main.Run");

    doc = reorderZOrder(doc, ins1.insertedId, "forward");
    expect(doc.controls[1]!.id).toBe(ins1.insertedId);
  });
});

describe("Workflow Designer & Simulation model (T4-07..T4-09)", () => {
  it("adds nodes/edges, rejects cycles and port mismatches, and simulates deterministically", () => {
    let wf = createEmptyWorkflow();
    const docNode = addWorkflowNode(wf, "document", { x: 200, y: 80 })!;
    wf = docNode.doc;
    const loopNode = addWorkflowNode(wf, "loop", { x: 400, y: 80 })!;
    wf = loopNode.doc;

    const e1 = addWorkflowEdge(wf, "n_1", "out", docNode.nodeId, "in");
    expect(e1.error).toBeUndefined();
    wf = e1.doc;

    const e2 = addWorkflowEdge(wf, docNode.nodeId, "out", loopNode.nodeId, "in");
    expect(e2.error).toBeUndefined();
    wf = e2.doc;

    // Cycle rejected
    const badCycle = addWorkflowEdge(wf, loopNode.nodeId, "done", docNode.nodeId, "in");
    expect(badCycle.error).toMatch(/Cycle/);
    expect(hasCycle(wf)).toBe(false);

    // Port mismatch rejected
    const badPort = addWorkflowEdge(wf, docNode.nodeId, "document", loopNode.nodeId, "in");
    expect(badPort.error).toMatch(/Incompatible/);

    const sim = simulateWorkflowMock(wf);
    expect(sim.mode).toBe("mock-simulation");
    expect(sim.status).toBe("completed");
    expect(sim.stepsExecuted).toBe(5); // trigger + document + 3 loop iterations
  });

  it("normalizes typed recorded actions and reports unsupported actions", () => {
    const res = normalizeRecordedActionsMock([
      { id: "1", actionType: "document.inspectActive", targetKind: "document" },
      { id: "2", actionType: "mouse.rawClick", targetKind: "screen" },
    ]);
    expect(res.workflow.nodes.length).toBe(2);
    expect(res.records[0]!.status).toBe("supported");
    expect(res.records[1]!.status).toBe("unsupported");
  });
});
