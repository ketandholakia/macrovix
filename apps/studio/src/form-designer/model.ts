import type { ControlKind } from "../../../../packages/protocol/src/visual.generated";

export type CoreControlKind =
  | "label"
  | "textInput"
  | "multilineInput"
  | "button"
  | "checkbox"
  | "radioButton"
  | "comboBox"
  | "listBox"
  | "numericInput"
  | "groupBox"
  | "panel";

export interface ControlBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface FormControl {
  id: string;
  type: ControlKind;
  name: string;
  tabIndex?: number;
  bounds: ControlBounds;
  properties: Record<string, unknown>;
  events: Record<string, string>;
  children?: FormControl[];
}

export interface FormDocument {
  schemaVersion: 1;
  id: string;
  name: string;
  title: string;
  width: number;
  height: number;
  events?: Record<string, string>;
  controls: FormControl[];
}

export interface ControlSpec {
  kind: CoreControlKind;
  label: string;
  isContainer: boolean;
  defaultSize: { width: number; height: number };
  defaultProperties: Record<string, unknown>;
  supportedEvents: readonly string[];
}

export const CONTROL_CATALOG: readonly ControlSpec[] = [
  { kind: "label", label: "Label", isContainer: false, defaultSize: { width: 120, height: 24 }, defaultProperties: { text: "Label", visible: true, enabled: true, color: "#1e293b", fontSize: 13 }, supportedEvents: [] },
  { kind: "textInput", label: "Text Input", isContainer: false, defaultSize: { width: 160, height: 28 }, defaultProperties: { text: "", placeholder: "Enter text...", visible: true, enabled: true }, supportedEvents: ["onChange"] },
  { kind: "multilineInput", label: "Multiline", isContainer: false, defaultSize: { width: 200, height: 72 }, defaultProperties: { text: "", placeholder: "Enter lines...", visible: true, enabled: true }, supportedEvents: ["onChange"] },
  { kind: "button", label: "Button", isContainer: false, defaultSize: { width: 100, height: 32 }, defaultProperties: { text: "Button", visible: true, enabled: true }, supportedEvents: ["onClick"] },
  { kind: "checkbox", label: "Checkbox", isContainer: false, defaultSize: { width: 140, height: 24 }, defaultProperties: { text: "Option", checked: false, visible: true, enabled: true }, supportedEvents: ["onChange"] },
  { kind: "radioButton", label: "Radio", isContainer: false, defaultSize: { width: 140, height: 24 }, defaultProperties: { text: "Choice", checked: false, visible: true, enabled: true }, supportedEvents: ["onChange"] },
  { kind: "comboBox", label: "Combo Box", isContainer: false, defaultSize: { width: 160, height: 28 }, defaultProperties: { items: "PDF,CDR,SVG", text: "PDF", visible: true, enabled: true }, supportedEvents: ["onChange"] },
  { kind: "listBox", label: "List Box", isContainer: false, defaultSize: { width: 160, height: 80 }, defaultProperties: { items: "Item 1,Item 2,Item 3", text: "Item 1", visible: true, enabled: true }, supportedEvents: ["onChange"] },
  { kind: "numericInput", label: "Numeric", isContainer: false, defaultSize: { width: 120, height: 28 }, defaultProperties: { value: 10, min: 0, max: 1000, step: 1, visible: true, enabled: true }, supportedEvents: ["onChange"] },
  { kind: "groupBox", label: "Group Box", isContainer: true, defaultSize: { width: 220, height: 140 }, defaultProperties: { text: "Group", visible: true, enabled: true }, supportedEvents: [] },
  { kind: "panel", label: "Panel", isContainer: true, defaultSize: { width: 220, height: 140 }, defaultProperties: { text: "", visible: true, enabled: true }, supportedEvents: [] },
];

export const MAX_FORM_CONTROLS = 256;
export const MAX_FORM_DEPTH = 8;
export const MAX_UNDO_HISTORY = 100;
export const MAX_UNDO_BYTES = 4 * 1024 * 1024;

export function getControlSpec(kind: string): ControlSpec | undefined {
  return CONTROL_CATALOG.find((item) => item.kind === kind);
}

export function createEmptyForm(id = "frm_main", name = "MainForm", title = "MacroVix Form"): FormDocument {
  return {
    schemaVersion: 1,
    id,
    name,
    title,
    width: 520,
    height: 360,
    controls: [],
  };
}

export function snapValue(value: number, gridPx: number | null): number {
  if (!gridPx || gridPx <= 1) return Math.round(value);
  return Math.round(value / gridPx) * gridPx;
}

export function flattenControls(controls: readonly FormControl[], depth = 1): Array<{ control: FormControl; depth: number }> {
  const out: Array<{ control: FormControl; depth: number }> = [];
  for (const ctrl of controls) {
    out.push({ control: ctrl, depth });
    if (ctrl.children && ctrl.children.length > 0) {
      out.push(...flattenControls(ctrl.children, depth + 1));
    }
  }
  return out;
}

export function findControl(controls: readonly FormControl[], id: string): FormControl | undefined {
  for (const ctrl of controls) {
    if (ctrl.id === id) return ctrl;
    if (ctrl.children) {
      const hit = findControl(ctrl.children, id);
      if (hit) return hit;
    }
  }
  return undefined;
}

function mapControls(
  controls: readonly FormControl[],
  fn: (ctrl: FormControl) => FormControl | null,
): FormControl[] {
  const next: FormControl[] = [];
  for (const ctrl of controls) {
    const mapped = fn(ctrl);
    if (!mapped) continue;
    if (mapped.children) {
      next.push({ ...mapped, children: mapControls(mapped.children, fn) });
    } else {
      next.push(mapped);
    }
  }
  return next;
}

export function insertControl(
  doc: FormDocument,
  kind: CoreControlKind,
  position: { x: number; y: number },
  parentId?: string,
): { doc: FormDocument; insertedId: string } | null {
  const spec = getControlSpec(kind);
  if (!spec) return null;
  const flat = flattenControls(doc.controls);
  if (flat.length >= MAX_FORM_CONTROLS) return null;

  const existingIds = new Set(flat.map((f) => f.control.id));
  const existingNames = new Set(flat.map((f) => f.control.name.toLowerCase()));
  let seq = flat.length + 1;
  while (existingIds.has(`ctrl_${seq}`)) seq += 1;
  const id = `ctrl_${seq}`;
  let nameSeq = seq;
  while (existingNames.has(`${kind}${nameSeq}`.toLowerCase())) nameSeq += 1;
  const name = `${kind}${nameSeq}`;
  const maxTab = flat.reduce((m, f) => Math.max(m, f.control.tabIndex ?? -1), -1);

  const newCtrl: FormControl = {
    id,
    type: kind,
    name,
    tabIndex: maxTab + 1,
    bounds: {
      x: Math.round(position.x),
      y: Math.round(position.y),
      width: spec.defaultSize.width,
      height: spec.defaultSize.height,
    },
    properties: { ...spec.defaultProperties },
    events: {},
    ...(spec.isContainer ? { children: [] } : {}),
  };

  if (parentId) {
    const parentEntry = flat.find((f) => f.control.id === parentId);
    if (!parentEntry || !getControlSpec(parentEntry.control.type)?.isContainer || parentEntry.depth >= MAX_FORM_DEPTH) {
      return null;
    }
    const controls = mapControls(doc.controls, (c) =>
      c.id === parentId ? { ...c, children: [...(c.children ?? []), newCtrl] } : c,
    );
    return { doc: { ...doc, controls }, insertedId: id };
  }

  return { doc: { ...doc, controls: [...doc.controls, newCtrl] }, insertedId: id };
}

export function moveControls(
  doc: FormDocument,
  ids: readonly string[],
  dx: number,
  dy: number,
  gridPx: number | null = null,
): FormDocument {
  const target = new Set(ids);
  return {
    ...doc,
    controls: mapControls(doc.controls, (c) =>
      target.has(c.id)
        ? {
            ...c,
            bounds: {
              ...c.bounds,
              x: snapValue(c.bounds.x + dx, gridPx),
              y: snapValue(c.bounds.y + dy, gridPx),
            },
          }
        : c,
    ),
  };
}

export function resizeControl(
  doc: FormDocument,
  id: string,
  bounds: ControlBounds,
  gridPx: number | null = null,
): FormDocument {
  const clamped: ControlBounds = {
    x: snapValue(bounds.x, gridPx),
    y: snapValue(bounds.y, gridPx),
    width: Math.max(16, snapValue(bounds.width, gridPx)),
    height: Math.max(16, snapValue(bounds.height, gridPx)),
  };
  return {
    ...doc,
    controls: mapControls(doc.controls, (c) => (c.id === id ? { ...c, bounds: clamped } : c)),
  };
}

export function alignControls(
  doc: FormDocument,
  ids: readonly string[],
  mode: "left" | "top" | "right" | "bottom",
): FormDocument {
  if (ids.length < 2) return doc;
  const selected = ids.map((id) => findControl(doc.controls, id)).filter((c): c is FormControl => Boolean(c));
  if (selected.length < 2) return doc;
  const target = new Set(ids);
  const anchorLeft = Math.min(...selected.map((c) => c.bounds.x));
  const anchorTop = Math.min(...selected.map((c) => c.bounds.y));
  const anchorRight = Math.max(...selected.map((c) => c.bounds.x + c.bounds.width));
  const anchorBottom = Math.max(...selected.map((c) => c.bounds.y + c.bounds.height));

  return {
    ...doc,
    controls: mapControls(doc.controls, (c) => {
      if (!target.has(c.id)) return c;
      if (mode === "left") return { ...c, bounds: { ...c.bounds, x: anchorLeft } };
      if (mode === "top") return { ...c, bounds: { ...c.bounds, y: anchorTop } };
      if (mode === "right") return { ...c, bounds: { ...c.bounds, x: anchorRight - c.bounds.width } };
      return { ...c, bounds: { ...c.bounds, y: anchorBottom - c.bounds.height } };
    }),
  };
}

export function updateControlProperty(
  doc: FormDocument,
  ids: readonly string[],
  key: string,
  value: unknown,
): FormDocument {
  const target = new Set(ids);
  return {
    ...doc,
    controls: mapControls(doc.controls, (c) =>
      target.has(c.id) ? { ...c, properties: { ...c.properties, [key]: value } } : c,
    ),
  };
}

export function resetControlProperty(
  doc: FormDocument,
  ids: readonly string[],
  key: string,
): FormDocument {
  const target = new Set(ids);
  return {
    ...doc,
    controls: mapControls(doc.controls, (c) => {
      if (!target.has(c.id)) return c;
      const spec = getControlSpec(c.type);
      const nextProps = { ...c.properties };
      if (spec && key in spec.defaultProperties) {
        nextProps[key] = spec.defaultProperties[key];
      } else {
        delete nextProps[key];
      }
      return { ...c, properties: nextProps };
    }),
  };
}

export function updateControlEvent(
  doc: FormDocument,
  id: string,
  eventName: string,
  handlerRef: string,
): FormDocument {
  return {
    ...doc,
    controls: mapControls(doc.controls, (c) => {
      if (c.id !== id) return c;
      const nextEvents = { ...c.events };
      if (handlerRef.trim().length === 0) {
        delete nextEvents[eventName];
      } else {
        nextEvents[eventName] = handlerRef.trim();
      }
      return { ...c, events: nextEvents };
    }),
  };
}

export function updateControlTabIndex(doc: FormDocument, id: string, tabIndex: number): FormDocument {
  const safe = Math.max(0, Math.min(65535, Math.floor(tabIndex)));
  return {
    ...doc,
    controls: mapControls(doc.controls, (c) => (c.id === id ? { ...c, tabIndex: safe } : c)),
  };
}

export function reorderZOrder(doc: FormDocument, id: string, direction: "forward" | "backward"): FormDocument {
  const reorderList = (list: readonly FormControl[]): FormControl[] => {
    const idx = list.findIndex((c) => c.id === id);
    if (idx !== -1) {
      const next = [...list];
      const swap = direction === "forward" ? idx + 1 : idx - 1;
      if (swap >= 0 && swap < next.length) {
        [next[idx], next[swap]] = [next[swap]!, next[idx]!];
      }
      return next;
    }
    return list.map((c) => (c.children ? { ...c, children: reorderList(c.children) } : c));
  };
  return { ...doc, controls: reorderList(doc.controls) };
}

export function deleteControls(doc: FormDocument, ids: readonly string[]): FormDocument {
  const target = new Set(ids);
  return {
    ...doc,
    controls: mapControls(doc.controls, (c) => (target.has(c.id) ? null : c)),
  };
}

export function duplicateControls(doc: FormDocument, ids: readonly string[]): { doc: FormDocument; newIds: string[] } {
  let current = doc;
  const newIds: string[] = [];
  for (const id of ids) {
    const orig = findControl(current.controls, id);
    if (!orig) continue;
    const spec = getControlSpec(orig.type);
    if (!spec) continue;
    const res = insertControl(current, spec.kind, { x: orig.bounds.x + 16, y: orig.bounds.y + 16 });
    if (!res) break;
    current = {
      ...res.doc,
      controls: mapControls(res.doc.controls, (c) =>
        c.id === res.insertedId
          ? {
              ...c,
              bounds: { ...c.bounds, width: orig.bounds.width, height: orig.bounds.height },
              properties: { ...orig.properties },
              events: { ...orig.events },
            }
          : c,
      ),
    };
    newIds.push(res.insertedId);
  }
  return { doc: current, newIds };
}

export interface UndoHistory<T> {
  past: readonly T[];
  present: T;
  future: readonly T[];
}

export function createHistory<T>(initial: T): UndoHistory<T> {
  return { past: [], present: initial, future: [] };
}

export function pushHistory<T>(history: UndoHistory<T>, next: T): UndoHistory<T> {
  let past = [...history.past, history.present].slice(-MAX_UNDO_HISTORY);
  let totalBytes = 0;
  const kept: T[] = [];
  for (let i = past.length - 1; i >= 0; i -= 1) {
    const size = JSON.stringify(past[i]).length;
    if (kept.length > 0 && totalBytes + size > MAX_UNDO_BYTES) break;
    totalBytes += size;
    kept.unshift(past[i]!);
  }
  return { past: kept, present: next, future: [] };
}

export function undoHistory<T>(history: UndoHistory<T>): UndoHistory<T> {
  if (history.past.length === 0) return history;
  const previous = history.past[history.past.length - 1]!;
  return {
    past: history.past.slice(0, -1),
    present: previous,
    future: [history.present, ...history.future].slice(0, MAX_UNDO_HISTORY),
  };
}

export function redoHistory<T>(history: UndoHistory<T>): UndoHistory<T> {
  if (history.future.length === 0) return history;
  const next = history.future[0]!;
  return {
    past: [...history.past, history.present].slice(-MAX_UNDO_HISTORY),
    present: next,
    future: history.future.slice(1),
  };
}
