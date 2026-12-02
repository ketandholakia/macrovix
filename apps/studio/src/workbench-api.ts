/**
 * Production workbench adapter: every operation goes through the typed,
 * ACL-authorized Tauri commands backed by the authoritative Rust workbench
 * service. The frontend passes project ids and workspace-relative paths only —
 * never absolute or raw filesystem paths. Document revisions are tracked
 * here: each read records the revision so the next save can carry it, and a
 * save failure reports the fixed, redacted backend error.
 */
import { invoke } from "@tauri-apps/api/core";
import type { DocumentRead, EncodingKind, LineEndingKind } from "./bridge";
import { decodeBytes, lineEndingOf } from "./encoding";

export interface DirectoryEntry {
  relativePath: string;
  isDirectory: boolean;
}

/** The versioned opaque revision token for documents never saved to disk. */
export const ZERO_REVISION = "mvxrev-0000000000000000000000000000000000000000000000000000000000000000";

export interface CreatedProject {
  projectId: string;
  name: string;
  manifestPath: string;
}

/** Mirrors the generated LayoutState contract (exact fields, no extras). */
export interface WorkbenchLayoutState {
  sidebarWidth?: number;
  bottomPanelHeight?: number;
  openTabs: { documentKey: string; relativePath: string }[];
  activeTabKey?: string;
  editorPositions?: {
    documentKey: string;
    line: number;
    column: number;
    selectionLine?: number;
    selectionColumn?: number;
  }[];
  editorGroups?: {
    tabs: { documentKey: string; relativePath: string }[];
    activeTabKey?: string;
  }[];
  editorViewStates?: {
    documentKey: string;
    groupId: string;
    state: string;
  }[];
}

export interface RecentProject {
  projectId: string;
  name: string;
  manifestPath: string;
  openedUtc: string;
}

export interface ProjectState {
  registration: { projectId: string; name: string; manifestPath: string; createdUtc: string };
  session: WorkbenchLayoutState | null;
  layout: WorkbenchLayoutState | null;
  recoveryBuffers: {
    bufferId: string;
    relativePath: string;
    isNewDocument: boolean;
    revision: string;
    sourceSha256: string;
    encoding: string;
    hasBom: boolean;
    lineEnding: string;
    content: string;
    savedUtc: string;
  }[];
}

export interface GitFileStatus {
  relativePath: string;
  indexStatus: string;
  worktreeStatus: string;
}

export interface GitDiff {
  staged: string;
  unstaged: string;
  recoveryRequired: boolean;
  mutationSnapshot?: GitMutationSnapshot;
}

export interface GitFilePrecondition {
  relativePath: string;
  sha256: string;
}

export interface GitMutationSnapshot {
  stateToken: string;
  head: string | null;
  branch: string | null;
  indexSha256: string | null;
  repositoryIdentity: string;
  selectedFiles: GitFilePrecondition[];
  stagedPaths: string[];
  stagedDiff: string;
  authorIdentity: string | null;
}

export interface GitStageResult {
  outcomes: { relativePath: string; staged: boolean }[];
  snapshot: GitMutationSnapshot;
}

export interface GitCommitResult {
  commit: string;
  branch: string;
  committedPaths: string[];
  message: string;
}

export class ProductionWorkbenchAdapter {
  private projectId?: string;
  /** Last-read revision token per relative path (case-insensitive keys). */
  private revisions = new Map<string, string>();

  async createProject(name: string): Promise<CreatedProject> {
    const result = await invoke<CreatedProject>("workbench_create_project", {
      request: { name, template: "starter" },
    });
    this.projectId = result.projectId;
    this.revisions.clear();
    return result;
  }

  get currentProjectId(): string | undefined {
    return this.projectId;
  }

  async gitStatus(): Promise<GitFileStatus[]> {
    return invoke<GitFileStatus[]>("git_status", {
      args: { projectId: this.requireProjectId() },
    });
  }

  async gitDiff(selectedPaths: string[] = []): Promise<GitDiff> {
    return invoke<GitDiff>("git_diff", {
      args: { projectId: this.requireProjectId(), selectedPaths },
    });
  }

  async gitStage(snapshot: GitMutationSnapshot, confirmed: boolean): Promise<GitStageResult> {
    return invoke<GitStageResult>("git_stage", {
      args: {
        projectId: this.requireProjectId(),
        expectedStateToken: snapshot.stateToken,
        selectedFiles: snapshot.selectedFiles,
        confirmed,
      },
    });
  }

  async gitCommit(
    snapshot: GitMutationSnapshot,
    message: string,
    confirmed: boolean,
  ): Promise<GitCommitResult> {
    return invoke<GitCommitResult>("git_commit", {
      args: {
        projectId: this.requireProjectId(),
        expectedStateToken: snapshot.stateToken,
        expectedAuthor: snapshot.authorIdentity,
        message,
        confirmed,
      },
    });
  }

  async listDirectory(relativePath: string): Promise<DirectoryEntry[]> {
    // The empty path names the project root; the backend convention is ".".
    const normalized = relativePath === "" ? "." : relativePath;
    const result = await invoke<{ entries: DirectoryEntry[] }>("workbench_list_directory", {
      args: { projectId: this.requireProjectId(), relativePath: normalized },
    });
    return result.entries;
  }

  async readDocument(relativePath: string): Promise<DocumentRead> {
    const result = await invoke<{
      bytes: number[];
      revision: string;
      encoding: string;
      lineEnding: string;
      hasBom: boolean;
    }>("workbench_read_document", {
      args: { projectId: this.requireProjectId(), relativePath },
    });
    this.revisions.set(relativePath.toLowerCase(), result.revision);
    const bytes = new Uint8Array(result.bytes);
    const encoding = (result.hasBom ? "utf-8-bom" : result.encoding === "utf-8" ? "utf-8" : "undetermined") as EncodingKind;
    // Undetermined bytes round-trip byte-exact through the latin-1 view, so an
    // unmodified save never converts a legacy file.
    const decoded = decodeBytes(bytes, encoding);
    return {
      bytes,
      revision: result.revision,
      encoding,
      lineEnding: lineEndingOf(decoded.text) as LineEndingKind,
    };
  }

  /** The adapter's last-read disk revision for a document (recovery snapshots
   * use it as the authoritative disk fingerprint). */
  diskRevisionOf(documentKey: string): string {
    return this.revisions.get(documentKey) ?? this.zeroRevision;
  }

  private readonly zeroRevision = "mvxrev-0000000000000000000000000000000000000000000000000000000000000000";

  async saveDocument(relativePath: string, bytes: Uint8Array): Promise<string> {
    return this.saveDocumentWithRevision(
      relativePath,
      bytes,
      this.revisions.get(relativePath.toLowerCase()) ?? this.zeroRevision,
    );
  }

  /** Save with an explicit expected revision (used by controlled replacement:
   * the revision captured at preview time, never a fresh re-read). */
  async saveDocumentWithRevision(relativePath: string, bytes: Uint8Array, expectedRevision: string): Promise<string> {
    const key = relativePath.toLowerCase();
    const result = await invoke<{ revision: string }>("workbench_save_document", {
      args: {
        projectId: this.requireProjectId(),
        relativePath,
        content: Array.from(bytes),
        expectedRevision,
      },
    });
    this.revisions.set(key, result.revision);
    return result.revision;
  }

  async rename(from: string, to: string): Promise<void> {
    await invoke("workbench_rename_document", {
      args: { projectId: this.requireProjectId(), from, to },
    });
    const revision = this.revisions.get(from.toLowerCase());
    this.revisions.delete(from.toLowerCase());
    if (revision !== undefined) this.revisions.set(to.toLowerCase(), revision);
  }

  async delete(relativePath: string): Promise<void> {
    await invoke("workbench_delete_document", {
      args: { projectId: this.requireProjectId(), relativePath, confirm: true },
    });
    this.revisions.delete(relativePath.toLowerCase());
  }

  get projectName(): string {
    return this.currentProjectId ?? "";
  }

  /** Attach to an already-registered project (reopen path). */
  openProject(projectId: string): void {
    this.projectId = projectId;
    this.revisions.clear();
  }

  async recentProjects(): Promise<RecentProject[]> {
    const result = await invoke<{ recent: RecentProject[] }>("workbench_list_projects");
    return result.recent;
  }

  async projectState(projectId: string): Promise<ProjectState> {
    return invoke<ProjectState>("workbench_project_state", {
      args: { projectId },
    });
  }

  async saveEditorSession(layout: WorkbenchLayoutState): Promise<void> {
    await invoke("workbench_save_editor_session", {
      args: { projectId: this.requireProjectId(), layout },
    });
  }

  async saveLayout(layout: WorkbenchLayoutState): Promise<void> {
    await invoke("workbench_save_layout", {
      args: { projectId: this.requireProjectId(), layout },
    });
  }

  async discardRecovery(bufferId: string): Promise<void> {
    await invoke("workbench_discard_recovery_buffer", {
      args: { projectId: this.requireProjectId(), bufferId },
    });
  }

  async saveRecoveryBuffer(buffer: {
    bufferId: string;
    relativePath: string;
    isNewDocument: boolean;
    revision: string;
    sourceSha256: string;
    encoding: string;
    hasBom: boolean;
    lineEnding: string;
    content: string;
    savedUtc: string;
  }): Promise<void> {
    await invoke("workbench_save_recovery_buffer", {
      args: { projectId: this.requireProjectId(), buffer },
    });
  }

  private requireProjectId(): string {
    if (!this.projectId) throw new Error("No project is open.");
    return this.projectId;
  }
}
