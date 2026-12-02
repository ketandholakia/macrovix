import { useEffect, useRef, useState } from "react";
import {
  type GitDiff,
  type GitFileStatus,
  type GitMutationSnapshot,
  ProductionWorkbenchAdapter,
} from "./workbench-api";

type GitPanelState =
  | { kind: "idle" }
  | { kind: "loading" }
  | { kind: "available"; files: GitFileStatus[]; diff: GitDiff }
  | { kind: "busy"; files: GitFileStatus[]; diff: GitDiff; action: string }
  | { kind: "error"; message: string };

export function GitInspectionPanel({
  adapter,
  projectId,
}: {
  adapter: ProductionWorkbenchAdapter | undefined;
  projectId: string | undefined;
}) {
  const [state, setState] = useState<GitPanelState>({ kind: "idle" });
  const [selected, setSelected] = useState<string[]>([]);
  const [message, setMessage] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const request = useRef(0);

  async function refresh(selectedPaths = selected) {
    if (!adapter || !projectId) return;
    const current = ++request.current;
    setState({ kind: "loading" });
    try {
      const [files, diff] = await Promise.all([
        adapter.gitStatus(),
        adapter.gitDiff(selectedPaths),
      ]);
      if (current === request.current) setState({ kind: "available", files, diff });
    } catch (error) {
      if (current !== request.current) return;
      const message = typeof error === "string"
        ? error
        : "Git inspection is unavailable. No workspace or repository changes were made.";
      setState({ kind: "error", message: `Git refresh failed: ${message}` });
    }
  }

  async function stage(snapshot: GitMutationSnapshot) {
    if (!adapter || !snapshot.selectedFiles.length) return;
    const paths = snapshot.selectedFiles.map((file) => file.relativePath);
    if (!window.confirm(`Stage only these selected files?\n\n${paths.join("\n")}\n\nExisting staged entries will be preserved.`)) return;
    setState({ kind: "busy", files: state.kind === "available" ? state.files : [], diff: { staged: snapshot.stagedDiff, unstaged: "", recoveryRequired: false }, action: "Staging…" });
    try {
      const result = await adapter.gitStage(snapshot, true);
      const current = ++request.current;
      setSelected([]);
      const files = await adapter.gitStatus();
      if (current === request.current) {
        setState({
          kind: "available",
          files,
          diff: {
            staged: result.snapshot.stagedDiff,
            unstaged: state.kind === "available" ? state.diff.unstaged : "",
            recoveryRequired: false,
            mutationSnapshot: result.snapshot,
          },
        });
      }
    } catch (error) {
      setState({ kind: "error", message: `Git stage failed: ${typeof error === "string" ? error : "refresh repository state before retrying."}` });
    }
  }

  async function commit(snapshot: GitMutationSnapshot) {
    if (!adapter || !snapshot.authorIdentity || !snapshot.stagedPaths.length) return;
    try {
      const live = await adapter.gitDiff();
      const current = live.mutationSnapshot;
      if (!current || current.stateToken !== snapshot.stateToken) {
        setNotice("Repository state changed. Review the refreshed complete staged preview, then explicitly confirm again.");
        const files = await adapter.gitStatus();
        setState({ kind: "available", files, diff: live });
        return;
      }
      snapshot = current;
    } catch (error) {
      setState({
        kind: "error",
        message: `Git commit preview failed: ${typeof error === "string" ? error : "refresh repository state before committing."}`,
      });
      return;
    }
    if (!window.confirm(`Create a local commit on ${snapshot.branch ?? "the current branch"} as ${snapshot.authorIdentity}?\n\nThis commits exactly the complete staged preview below. No push will occur.`)) return;
    setNotice(null);
    setState({ kind: "busy", files: state.kind === "available" ? state.files : [], diff: { staged: snapshot.stagedDiff, unstaged: "", recoveryRequired: false }, action: "Committing…" });
    try {
      const result = await adapter.gitCommit(snapshot, message, true);
      setMessage("");
      await refresh();
      window.alert(`Local commit created: ${result.commit}`);
    } catch (error) {
      setState({ kind: "error", message: `Git commit failed: ${typeof error === "string" ? error : "outcome unavailable; inspect recovery state before retrying."}` });
    }
  }

  useEffect(() => {
    request.current += 1;
    setState({ kind: "idle" });
  }, [projectId]);

  useEffect(() => {
    if (adapter && projectId) void refresh();
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [adapter, projectId]);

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
      {state.kind === "busy" && <p role="status">{state.action}</p>}
      {notice && <p role="status">{notice}</p>}
      {state.kind === "available" && (
        <>
          <p role="status">
            {state.files.length === 0 ? "Working tree clean." : `${state.files.length} changed path(s).`}
            {" "}Local staging and commits require the active workbench write grant.
          </p>
          {state.diff.recoveryRequired && (
            <p role="alert">
              Git recovery is unresolved. Staging and commits are disabled; preserve the repository
              and recovery records for operator reconciliation.
            </p>
          )}
          <ul aria-label="Git changed files">
            {state.files.map((file) => (
              <li key={file.relativePath}>
                <label>
                  <input
                    type="checkbox"
                    aria-label={`Select ${file.relativePath} for staging`}
                    checked={selected.includes(file.relativePath)}
                    onChange={(event) => {
                      const paths = event.target.checked
                        ? [...selected, file.relativePath]
                        : selected.filter((path) => path !== file.relativePath);
                      setSelected(paths);
                      void refresh(paths);
                    }}
                  />
                  <code>{statusLabel(file)}</code>{" "}{file.relativePath}
                </label>
              </li>
            ))}
          </ul>
          <button
            disabled={state.diff.recoveryRequired || !selected.length || !state.diff.mutationSnapshot?.selectedFiles.length}
            onClick={() => state.diff.mutationSnapshot && void stage(state.diff.mutationSnapshot)}
          >
            Stage selected files…
          </button>
          <h4>Staged diff</h4>
          <pre aria-label="Complete staged-content preview">{state.diff.mutationSnapshot?.stagedDiff || state.diff.staged || "No staged changes."}</pre>
          {state.diff.mutationSnapshot?.stagedPaths.length ? (
            <>
              <label>
                Commit message
                <textarea value={message} onChange={(event) => setMessage(event.target.value)} maxLength={4096} />
              </label>
              <p>Author: {state.diff.mutationSnapshot.authorIdentity ?? "Unsupported author identity"}</p>
              <button
                disabled={state.diff.recoveryRequired || !message.trim() || !state.diff.mutationSnapshot.authorIdentity}
                onClick={() => state.diff.mutationSnapshot && void commit(state.diff.mutationSnapshot)}
              >
                Confirm local commit…
              </button>
            </>
          ) : null}
          <h4>Unstaged diff</h4>
          <pre aria-label="Unstaged Git diff">{state.diff.unstaged || "No unstaged changes."}</pre>
        </>
      )}
    </section>
  );
}
