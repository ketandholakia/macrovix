import { useEffect, useRef, useState } from "react";
import {
  type GitDiff,
  type GitFileStatus,
  ProductionWorkbenchAdapter,
} from "./workbench-api";

type GitPanelState =
  | { kind: "idle" }
  | { kind: "loading" }
  | { kind: "available"; files: GitFileStatus[]; diff: GitDiff }
  | { kind: "error"; message: string };

export function GitInspectionPanel({
  adapter,
  projectId,
}: {
  adapter: ProductionWorkbenchAdapter | undefined;
  projectId: string | undefined;
}) {
  const [state, setState] = useState<GitPanelState>({ kind: "idle" });
  const request = useRef(0);

  async function refresh() {
    if (!adapter || !projectId) return;
    const current = ++request.current;
    setState({ kind: "loading" });
    try {
      const [files, diff] = await Promise.all([adapter.gitStatus(), adapter.gitDiff()]);
      if (current === request.current) setState({ kind: "available", files, diff });
    } catch (error) {
      if (current !== request.current) return;
      const message = typeof error === "string"
        ? error
        : "Git inspection is unavailable. No workspace or repository changes were made.";
      setState({ kind: "error", message });
    }
  }

  useEffect(() => {
    request.current += 1;
    setState({ kind: "idle" });
  }, [projectId]);

  const statusLabel = (file: GitFileStatus) =>
    `${file.indexStatus === " " ? "·" : file.indexStatus}${file.worktreeStatus === " " ? "·" : file.worktreeStatus}`;

  return (
    <section className="sidebar-section git-inspection" aria-label="Git Inspection">
      <h3>Git Inspection</h3>
      {!projectId && <p role="status">Open or create a registered project to inspect Git status.</p>}
      {projectId && !adapter && (
        <p role="status">Git inspection is unavailable for the simulated workbench.</p>
      )}
      {adapter && projectId && (
        <button onClick={() => void refresh()} disabled={state.kind === "loading"}>
          {state.kind === "loading" ? "Inspecting…" : "Refresh Git status"}
        </button>
      )}
      {state.kind === "error" && <p role="alert">{state.message}</p>}
      {state.kind === "available" && (
        <>
          <p role="status">
            {state.files.length === 0 ? "Working tree clean." : `${state.files.length} changed path(s).`}
            {" "}Read-only inspection; staging and commits are unavailable.
          </p>
          <ul aria-label="Git changed files">
            {state.files.map((file) => (
              <li key={file.relativePath}>
                <code>{statusLabel(file)}</code>{" "}{file.relativePath}
              </li>
            ))}
          </ul>
          <h4>Staged diff</h4>
          <pre aria-label="Staged Git diff">{state.diff.staged || "No staged changes."}</pre>
          <h4>Unstaged diff</h4>
          <pre aria-label="Unstaged Git diff">{state.diff.unstaged || "No unstaged changes."}</pre>
        </>
      )}
    </section>
  );
}
