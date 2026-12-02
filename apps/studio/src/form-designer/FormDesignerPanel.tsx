import React, { useMemo, useState } from "react";
import {
  CONTROL_CATALOG,
  alignControls,
  createEmptyForm,
  createHistory,
  deleteControls,
  duplicateControls,
  findControl,
  flattenControls,
  getControlSpec,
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
  type CoreControlKind,
  type FormControl,
  type FormDocument,
} from "./model";

import type {
  EventBindingResolution,
  FormValidateResult,
} from "../../../../packages/protocol/src/visual.generated";
import { invokeFormResolveEvents, invokeFormValidate } from "../visual-api";

export interface FormDesignerPanelProps {
  projectId?: string | undefined;
  onSaveJson?: ((relativePath: string, content: string) => Promise<void> | void) | undefined;
}

export function FormDesignerPanel({ projectId, onSaveJson }: FormDesignerPanelProps): React.JSX.Element {
  const [history, setHistory] = useState(() => createHistory<FormDocument>(createEmptyForm()));
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [mode, setMode] = useState<"design" | "preview">("design");
  const [snapGrid, setSnapGrid] = useState<boolean>(true);
  const [zoom, setZoom] = useState<number>(1);
  const [savePath, setSavePath] = useState<string>("forms/main.form.json");
  const [previewValues, setPreviewValues] = useState<Record<string, unknown>>({});
  const [previewEvents, setPreviewEvents] = useState<string[]>([]);
  const [validationResult, setValidationResult] = useState<FormValidateResult | null>(null);
  const [eventResolutions, setEventResolutions] = useState<readonly EventBindingResolution[]>([]);
  const [backendError, setBackendError] = useState<string | null>(null);

  const doc = history.present;
  const flat = useMemo(() => flattenControls(doc.controls), [doc.controls]);
  const primarySelected = selectedIds.length === 1 ? findControl(doc.controls, selectedIds[0]!) : undefined;

  function commit(next: FormDocument): void {
    setHistory((prev) => pushHistory(prev, next));
  }

  async function runBackendValidationAndSave(): Promise<void> {
    if (!onSaveJson) return;
    setBackendError(null);
    const jsonText = JSON.stringify(doc, null, 2);
    if (projectId) {
      try {
        const res = await invokeFormValidate({
          projectId,
          relativePath: savePath,
          content: jsonText,
        });
        setValidationResult(res);
        if (!res.valid) {
          setBackendError("Save refused: Rust Form IR validation failed.");
          return;
        }
        const evRes = await invokeFormResolveEvents({
          projectId,
          relativePath: savePath,
          content: jsonText,
          indexGeneration: 0,
        });
        setEventResolutions(evRes.bindings);
      } catch (err) {
        setBackendError(err instanceof Error ? err.message : String(err));
        return;
      }
    }
    await onSaveJson(savePath, jsonText);
  }

  async function runBackendValidateOnly(): Promise<void> {
    if (!projectId) return;
    setBackendError(null);
    try {
      const jsonText = JSON.stringify(doc, null, 2);
      const res = await invokeFormValidate({ projectId, relativePath: savePath, content: jsonText });
      setValidationResult(res);
      const evRes = await invokeFormResolveEvents({
        projectId,
        relativePath: savePath,
        content: jsonText,
        indexGeneration: 0,
      });
      setEventResolutions(evRes.bindings);
    } catch (err) {
      setBackendError(err instanceof Error ? err.message : String(err));
    }
  }

  function handleInsert(kind: CoreControlKind): void {
    const res = insertControl(doc, kind, { x: 24 + (flat.length % 6) * 16, y: 24 + (flat.length % 6) * 44 });
    if (!res) return;
    commit(res.doc);
    setSelectedIds([res.insertedId]);
  }

  function handleSelect(id: string, multi: boolean): void {
    if (multi) {
      setSelectedIds((prev) => (prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]));
    } else {
      setSelectedIds([id]);
    }
  }

  function handleKeyDown(event: React.KeyboardEvent<HTMLDivElement>): void {
    if (mode !== "design" || selectedIds.length === 0) return;
    const step = event.shiftKey ? 8 : 1;
    if (event.key === "ArrowLeft") { event.preventDefault(); commit(moveControls(doc, selectedIds, -step, 0, snapGrid ? 8 : null)); }
    if (event.key === "ArrowRight") { event.preventDefault(); commit(moveControls(doc, selectedIds, step, 0, snapGrid ? 8 : null)); }
    if (event.key === "ArrowUp") { event.preventDefault(); commit(moveControls(doc, selectedIds, 0, -step, snapGrid ? 8 : null)); }
    if (event.key === "ArrowDown") { event.preventDefault(); commit(moveControls(doc, selectedIds, 0, step, snapGrid ? 8 : null)); }
    if (event.key === "Delete") { event.preventDefault(); commit(deleteControls(doc, selectedIds)); setSelectedIds([]); }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "z") { event.preventDefault(); setHistory((h) => undoHistory(h)); }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "y") { event.preventDefault(); setHistory((h) => redoHistory(h)); }
  }

  function recordSimulatedEvent(ctrl: FormControl, eventName: string): void {
    const handler = ctrl.events[eventName] ?? "(unbound)";
    setPreviewEvents((prev) => [
      `[Simulated] ${ctrl.name}.${eventName} -> ${handler}`,
      ...prev.slice(0, 24),
    ]);
  }

  function renderAllowlistedPreviewControl(ctrl: FormControl): React.JSX.Element {
    const text = String(ctrl.properties.text ?? "");
    const enabled = ctrl.properties.enabled !== false;
    const visible = ctrl.properties.visible !== false;
    if (!visible) return <React.Fragment key={ctrl.id} />;
    const boxStyle: React.CSSProperties = {
      position: "absolute",
      left: `${ctrl.bounds.x}px`,
      top: `${ctrl.bounds.y}px`,
      width: `${ctrl.bounds.width}px`,
      height: `${ctrl.bounds.height}px`,
    };

    switch (ctrl.type) {
      case "label":
        return <span key={ctrl.id} style={boxStyle}>{text}</span>;
      case "button":
        return (
          <button key={ctrl.id} type="button" style={boxStyle} disabled={!enabled}
            onClick={() => recordSimulatedEvent(ctrl, "onClick")}>
            {text || ctrl.name}
          </button>
        );
      case "textInput":
        return (
          <input key={ctrl.id} type="text" style={boxStyle} disabled={!enabled}
            aria-label={ctrl.name}
            placeholder={String(ctrl.properties.placeholder ?? "")}
            value={String(previewValues[ctrl.id] ?? text)}
            onChange={(e) => {
              setPreviewValues((v) => ({ ...v, [ctrl.id]: e.currentTarget.value }));
              recordSimulatedEvent(ctrl, "onChange");
            }} />
        );
      case "multilineInput":
        return (
          <textarea key={ctrl.id} style={boxStyle} disabled={!enabled}
            aria-label={ctrl.name}
            value={String(previewValues[ctrl.id] ?? text)}
            onChange={(e) => {
              setPreviewValues((v) => ({ ...v, [ctrl.id]: e.currentTarget.value }));
              recordSimulatedEvent(ctrl, "onChange");
            }} />
        );
      case "checkbox":
        return (
          <label key={ctrl.id} style={boxStyle}>
            <input type="checkbox" disabled={!enabled}
              checked={Boolean(previewValues[ctrl.id] ?? ctrl.properties.checked)}
              onChange={(e) => {
                setPreviewValues((v) => ({ ...v, [ctrl.id]: e.currentTarget.checked }));
                recordSimulatedEvent(ctrl, "onChange");
              }} />
            {text}
          </label>
        );
      case "radioButton":
        return (
          <label key={ctrl.id} style={boxStyle}>
            <input type="radio" disabled={!enabled}
              checked={Boolean(previewValues[ctrl.id] ?? ctrl.properties.checked)}
              onChange={(e) => {
                setPreviewValues((v) => ({ ...v, [ctrl.id]: e.currentTarget.checked }));
                recordSimulatedEvent(ctrl, "onChange");
              }} />
            {text}
          </label>
        );
      case "comboBox": {
        const items = String(ctrl.properties.items ?? "").split(",").map((s) => s.trim()).filter(Boolean);
        return (
          <select key={ctrl.id} style={boxStyle} disabled={!enabled} aria-label={ctrl.name}
            value={String(previewValues[ctrl.id] ?? text)}
            onChange={(e) => {
              setPreviewValues((v) => ({ ...v, [ctrl.id]: e.currentTarget.value }));
              recordSimulatedEvent(ctrl, "onChange");
            }}>
            {items.map((opt) => <option key={opt} value={opt}>{opt}</option>)}
          </select>
        );
      }
      case "listBox": {
        const items = String(ctrl.properties.items ?? "").split(",").map((s) => s.trim()).filter(Boolean);
        return (
          <select key={ctrl.id} multiple style={boxStyle} disabled={!enabled} aria-label={ctrl.name}
            onChange={() => recordSimulatedEvent(ctrl, "onChange")}>
            {items.map((opt) => <option key={opt} value={opt}>{opt}</option>)}
          </select>
        );
      }
      case "numericInput":
        return (
          <input key={ctrl.id} type="number" style={boxStyle} disabled={!enabled} aria-label={ctrl.name}
            min={Number(ctrl.properties.min ?? 0)} max={Number(ctrl.properties.max ?? 1000)}
            step={Number(ctrl.properties.step ?? 1)}
            value={Number(previewValues[ctrl.id] ?? ctrl.properties.value ?? 0)}
            onChange={(e) => {
              setPreviewValues((v) => ({ ...v, [ctrl.id]: Number(e.currentTarget.value) }));
              recordSimulatedEvent(ctrl, "onChange");
            }} />
        );
      case "groupBox":
      case "panel":
        return (
          <fieldset key={ctrl.id} style={boxStyle} disabled={!enabled}>
            {text && <legend>{text}</legend>}
            {(ctrl.children ?? []).map(renderAllowlistedPreviewControl)}
          </fieldset>
        );
      default:
        return <div key={ctrl.id} style={boxStyle}>[Unsupported: {ctrl.type}]</div>;
    }
  }

  return (
    <div className="sidebar-section" onKeyDown={handleKeyDown} tabIndex={0} aria-label="Visual Form Designer">
      <h3>Form Designer</h3>
      <div className="explorer-actions">
        <button type="button" onClick={() => setMode(mode === "design" ? "preview" : "design")}>
          {mode === "design" ? "Preview" : "Design"}
        </button>
        <button type="button" onClick={() => setSnapGrid((s) => !s)}>
          Grid: {snapGrid ? "8px" : "Off"}
        </button>
        <button type="button" disabled={history.past.length === 0} onClick={() => setHistory((h) => undoHistory(h))}>Undo</button>
        <button type="button" disabled={history.future.length === 0} onClick={() => setHistory((h) => redoHistory(h))}>Redo</button>
        <select aria-label="Zoom" value={String(zoom)} onChange={(e) => setZoom(Number(e.currentTarget.value))}>
          <option value="0.5">50%</option>
          <option value="1">100%</option>
          <option value="1.5">150%</option>
        </select>
      </div>

      {mode === "design" ? (
        <>
          <div>
            <strong>Toolbox:</strong>{" "}
            {CONTROL_CATALOG.map((spec) => (
              <button key={spec.kind} type="button" onClick={() => handleInsert(spec.kind)}>
                +{spec.label}
              </button>
            ))}
          </div>

          {selectedIds.length >= 2 && (
            <div>
              <strong>Align:</strong>{" "}
              <button type="button" onClick={() => commit(alignControls(doc, selectedIds, "left"))}>Left</button>
              <button type="button" onClick={() => commit(alignControls(doc, selectedIds, "top"))}>Top</button>
              <button type="button" onClick={() => commit(alignControls(doc, selectedIds, "right"))}>Right</button>
            </div>
          )}

          {selectedIds.length > 0 && (
            <div>
              <button type="button" onClick={() => {
                const dup = duplicateControls(doc, selectedIds);
                commit(dup.doc);
                setSelectedIds(dup.newIds);
              }}>Duplicate</button>
              <button type="button" onClick={() => { commit(deleteControls(doc, selectedIds)); setSelectedIds([]); }}>Delete</button>
            </div>
          )}

          <div
            aria-label="Form Canvas"
            style={{
              position: "relative",
              width: `${doc.width * zoom}px`,
              height: `${doc.height * zoom}px`,
              border: "1px solid #64748b",
              background: "#f8fafc",
              overflow: "hidden",
              marginTop: "6px",
            }}
          >
            {flat.map(({ control }) => {
              const selected = selectedIds.includes(control.id);
              return (
                <div
                  key={control.id}
                  role="button"
                  tabIndex={0}
                  aria-label={`Control ${control.name}`}
                  onClick={(e) => { e.stopPropagation(); handleSelect(control.id, e.ctrlKey || e.metaKey); }}
                  style={{
                    position: "absolute",
                    left: `${control.bounds.x * zoom}px`,
                    top: `${control.bounds.y * zoom}px`,
                    width: `${control.bounds.width * zoom}px`,
                    height: `${control.bounds.height * zoom}px`,
                    border: selected ? "2px solid #2563eb" : "1px dashed #94a3b8",
                    background: "rgba(255,255,255,0.85)",
                    color: "#0f172a",
                    fontSize: "11px",
                    padding: "2px",
                    boxSizing: "border-box",
                    cursor: "pointer",
                  }}
                >
                  {String(control.properties.text ?? control.name)}
                </div>
              );
            })}
          </div>
        </>
      ) : (
        <div>
          <p><strong>Isolated Preview</strong> (allowlisted React controls; VBA is never executed)</p>
          <div
            aria-label="Form Preview Surface"
            style={{
              position: "relative",
              width: `${doc.width}px`,
              height: `${doc.height}px`,
              border: "1px solid #334155",
              background: "#ffffff",
              color: "#0f172a",
              overflow: "hidden",
            }}
          >
            {doc.controls.map(renderAllowlistedPreviewControl)}
          </div>
          <div>
            <strong>Simulated Events:</strong>
            <ul>
              {previewEvents.map((ev, i) => <li key={i}>{ev}</li>)}
            </ul>
          </div>
        </div>
      )}

      {primarySelected && (
        <div>
          <h4>Property Inspector: {primarySelected.name} ({primarySelected.type})</h4>
          <label>X <input type="number" value={primarySelected.bounds.x} onChange={(e) => commit(resizeControl(doc, primarySelected.id, { ...primarySelected.bounds, x: Number(e.currentTarget.value) }))} /></label>
          <label>Y <input type="number" value={primarySelected.bounds.y} onChange={(e) => commit(resizeControl(doc, primarySelected.id, { ...primarySelected.bounds, y: Number(e.currentTarget.value) }))} /></label>
          <label>W <input type="number" value={primarySelected.bounds.width} onChange={(e) => commit(resizeControl(doc, primarySelected.id, { ...primarySelected.bounds, width: Number(e.currentTarget.value) }))} /></label>
          <label>H <input type="number" value={primarySelected.bounds.height} onChange={(e) => commit(resizeControl(doc, primarySelected.id, { ...primarySelected.bounds, height: Number(e.currentTarget.value) }))} /></label>
          <label>Text
            <input type="text" value={String(primarySelected.properties.text ?? "")}
              onChange={(e) => commit(updateControlProperty(doc, [primarySelected.id], "text", e.currentTarget.value))} />
          </label>
          <button type="button" onClick={() => commit(resetControlProperty(doc, [primarySelected.id], "text"))}>Reset Text</button>
          <label>Tab Index
            <input type="number" min={0} max={65535} value={primarySelected.tabIndex ?? 0}
              onChange={(e) => commit(updateControlTabIndex(doc, primarySelected.id, Number(e.currentTarget.value)))} />
          </label>
          {(getControlSpec(primarySelected.type)?.supportedEvents ?? []).map((evName) => (
            <label key={evName}>
              Event {evName}
              <input type="text" placeholder="vba:Module.Proc or workflow:id"
                value={primarySelected.events[evName] ?? ""}
                onChange={(e) => commit(updateControlEvent(doc, primarySelected.id, evName, e.currentTarget.value))} />
            </label>
          ))}
        </div>
      )}

      <div>
        <h4>Hierarchy &amp; Tab Order ({flat.length})</h4>
        <ul>
          {flat.map(({ control, depth }) => (
            <li key={control.id}>
              <button type="button" onClick={() => setSelectedIds([control.id])}>
                {"-".repeat(depth)} {control.name} (tab {control.tabIndex ?? 0})
              </button>
              <button type="button" onClick={() => commit(reorderZOrder(doc, control.id, "forward"))}>↑</button>
              <button type="button" onClick={() => commit(reorderZOrder(doc, control.id, "backward"))}>↓</button>
            </li>
          ))}
        </ul>
      </div>

      {onSaveJson && (
        <div>
          <input aria-label="Form save path" value={savePath} onChange={(e) => setSavePath(e.currentTarget.value)} />
          {projectId && (
            <button type="button" onClick={() => void runBackendValidateOnly()}>
              Validate (Rust)
            </button>
          )}
          <button type="button" onClick={() => void runBackendValidationAndSave()}>
            Save Form IR
          </button>
          {backendError && <p role="alert">{backendError}</p>}
          {validationResult && (
            <p>
              Validation: {validationResult.valid ? "VALID" : "INVALID"} ({validationResult.controlCount} controls, depth {validationResult.maxDepth})
            </p>
          )}
          {eventResolutions.length > 0 && (
            <ul>
              {eventResolutions.map((b, i) => (
                <li key={i}>{b.controlId}.{b.eventName} [{b.status}]: {b.detail}</li>
              ))}
            </ul>
          )}
        </div>
      )}
    </div>
  );
}
