import { useState, useSyncExternalStore, type ComponentType } from "react";
import type { AiMode } from "../../../../packages/protocol/src/ai.generated";
import { ModelSettings } from "./ModelSettings";
import { MAX_PROMPT_BYTES, type AiController, type DiffReview } from "./model";

const MODES: readonly { value: AiMode; label: string; hint: string }[] = [
  { value: "ask", label: "Ask", hint: "Answers only. No tools." },
  { value: "plan", label: "Plan", hint: "Read-only tools." },
  { value: "edit", label: "Edit", hint: "May propose changes for your review." },
  { value: "agent", label: "Agent", hint: "Several steps; you approve each tool." },
  { value: "debug", label: "Debug", hint: "Read-only tools." },
  { value: "review", label: "Review", hint: "Read-only tools." },
];

export interface DiffViewProps {
  readonly before: string;
  readonly after: string;
}

export function AiPanel({
  controller,
  DiffView,
  hasUnsavedChanges,
  projectId,
  openFile,
}: {
  controller: AiController;
  DiffView: ComponentType<DiffViewProps>;
  /** True when an open editor holds unsaved text for this workspace path. */
  hasUnsavedChanges: (relativePath: string) => boolean;
  projectId: string | undefined;
  /** Project-relative path of the file in the active editor. */
  openFile: string | undefined;
}) {
  const state = useSyncExternalStore(controller.subscribe, controller.getState, controller.getState);
  const [mode, setMode] = useState<AiMode>("ask");
  const [prompt, setPrompt] = useState("");
  const [includeFile, setIncludeFile] = useState(false);
  const [includeDiff, setIncludeDiff] = useState(false);

  if (state.phase === "unavailable") {
    return (
      <div className="sidebar-section ai-panel">
        <h3>AI</h3>
        <p className="metadata-state">
          AI is not available in this build. Nothing is collected or sent, and everything else in Studio works offline.
        </p>
      </div>
    );
  }

  const tooLong = new TextEncoder().encode(prompt).length > MAX_PROMPT_BYTES;
  const canStart = state.phase === "idle" || state.phase === "done" || state.phase === "error";

  return (
    <div className="sidebar-section ai-panel">
      <h3>AI</h3>
      <ModelSettings controller={controller} />
      {!projectId && <p className="metadata-state">Open a project to use AI.</p>}
      {canStart && projectId && (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            void controller.start(mode, prompt, {
              projectId,
              paths: includeFile && openFile ? [openFile] : [],
              includeGitDiff: includeDiff,
            });
          }}
        >
          <label>
            Mode
            <select value={mode} onChange={(event) => setMode(event.currentTarget.value as AiMode)}>
              {MODES.map((entry) => <option key={entry.value} value={entry.value}>{entry.label}</option>)}
            </select>
          </label>
          <p className="ai-hint">{MODES.find((entry) => entry.value === mode)?.hint}</p>
          <label>
            Request
            <textarea rows={5} value={prompt} onChange={(event) => setPrompt(event.currentTarget.value)} />
          </label>
          {openFile && (
            <label className="ai-check">
              <input type="checkbox" checked={includeFile} onChange={(event) => setIncludeFile(event.currentTarget.checked)} />
              Include {openFile} (saved version)
            </label>
          )}
          <label className="ai-check">
            <input type="checkbox" checked={includeDiff} onChange={(event) => setIncludeDiff(event.currentTarget.checked)} />
            Include Git diff
          </label>
          {tooLong && <p role="alert">The request is too long (limit {MAX_PROMPT_BYTES} bytes).</p>}
          <button type="submit" disabled={!prompt.trim() || tooLong}>Preview what would be sent</button>
        </form>
      )}
      {state.phase === "idle" && state.notice && <p role="status">{state.notice}</p>}
      {state.phase === "done" && (
        <section role="status">
          {state.simulated && <p><strong>Simulated</strong> — no AI model is connected.</p>}
          {state.model && <p className="ai-hint">Answer from {state.model}</p>}
          <pre className="ai-text">{state.text}</pre>
        </section>
      )}
      {state.phase === "error" && <p role="alert">{state.message}</p>}
      {state.phase === "working" && (
        <>
          <p role="status">{state.label}</p>
          {state.cancellable && <button onClick={() => void controller.cancel()}>Cancel</button>}
        </>
      )}

      {state.phase === "context" && (
        <section aria-label="Outbound context">
          <h4>Review before sending</h4>
          <p>
            {state.preview.destination
              ? <>Goes to <strong>{state.preview.destination}</strong> on this computer.</>
              : "No model is on: the answer is simulated and nothing leaves Studio."}
          </p>
          <p>
            {state.preview.pack.items.length} item(s), {state.preview.pack.totalBytes} bytes, plus your request.
            Redaction can miss secrets, so check the contents.
          </p>
          {state.preview.pack.truncated && <p role="alert">Some content was cut off or left out to stay within limits.</p>}
          <details>
            <summary>Your request</summary>
            <pre className="ai-text">{state.prompt}</pre>
          </details>
          {state.preview.entries.map(({ item, content }, index) => (
            <details key={index}>
              <summary>
                {item.sourcePath || "(unnamed)"} · {item.provenance} · {item.byteCount} B{item.redacted ? " · redacted" : ""}
              </summary>
              <pre className="ai-text">{content}</pre>
            </details>
          ))}
          <div className="ai-actions">
            <button onClick={() => void controller.decideContext("approved")}>Send</button>
            <button onClick={() => void controller.decideContext("rejected")}>Don't send</button>
          </div>
        </section>
      )}

      {state.phase === "tool" && (
        <section aria-label="Tool approval">
          <h4>Allow this tool once?</h4>
          <p><strong>{state.call.name}</strong></p>
          <p>Allowing it also sends the result to the model, with recognised secrets redacted.</p>
          <pre className="ai-text">{state.arguments || "(no arguments)"}</pre>
          <div className="ai-actions">
            <button onClick={() => void controller.decideTool("approved")}>Allow once</button>
            <button onClick={() => void controller.decideTool("rejected")}>Deny</button>
            <button onClick={() => void controller.cancel()}>Stop</button>
          </div>
        </section>
      )}

      {state.phase === "diff" && (
        <ProposalDialog
          review={state.review}
          approved={state.approved}
          unsaved={hasUnsavedChanges(state.review.proposal.targetPath)}
          controller={controller}
          DiffView={DiffView}
        />
      )}
    </div>
  );
}

function ProposalDialog({ review, approved, unsaved, controller, DiffView }: {
  review: DiffReview;
  approved: boolean;
  unsaved: boolean;
  controller: AiController;
  DiffView: ComponentType<DiffViewProps>;
}) {
  return (
    <div className="palette-overlay" role="presentation">
      <div className="conflict-dialog" role="dialog" aria-modal="true" aria-label="Proposed change">
        <h4>Proposed change — {review.proposal.targetPath}</h4>
        <p>{review.proposal.summary}</p>
        <p>Current file compared with the proposal. {approved ? "Approved, not yet written." : "Nothing has been written."}</p>
        <DiffView before={review.before} after={review.after} />
        {unsaved && (
          <p role="alert">This file has unsaved changes in the editor. Save or discard them, then ask again.</p>
        )}
        <div className="conflict-actions">
          {approved ? (
            <>
              <button disabled={unsaved} onClick={() => void controller.apply()}>Apply to file</button>
              <button onClick={() => void controller.cancel()}>Don't apply</button>
            </>
          ) : (
            <>
              <button disabled={unsaved} onClick={() => void controller.decideProposal("approved")}>Approve</button>
              <button onClick={() => void controller.decideProposal("rejected")}>Reject</button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
