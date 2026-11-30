/**
 * Production workbench adapter: every operation goes through the typed,
 * ACL-authorized Tauri commands backed by the authoritative Rust workbench
 * service. The frontend passes project ids and workspace-relative paths only —
 * never absolute or raw filesystem paths. Document revisions are tracked
 * here: each read records the revision so the next save can carry it, and a
 * save failure reports the fixed, redacted backend error.
 */
import { invoke } from "@tauri-apps/api/core";

export interface DirectoryEntry {
  relativePath: string;
  isDirectory: boolean;
}

export interface CreatedProject {
  projectId: string;
  name: string;
  manifestPath: string;
}

export class ProductionWorkbenchAdapter {
  private projectId?: string;
  /** Last-read revision per relative path (case-insensitive keys). */
  private revisions = new Map<string, number>();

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

  async listDirectory(relativePath: string): Promise<DirectoryEntry[]> {
    // The empty path names the project root; the backend convention is ".".
    const normalized = relativePath === "" ? "." : relativePath;
    const result = await invoke<{ entries: DirectoryEntry[] }>("workbench_list_directory", {
      args: { projectId: this.requireProjectId(), relativePath: normalized },
    });
    return result.entries;
  }

  async readDocument(relativePath: string): Promise<Uint8Array> {
    const result = await invoke<{
      bytes: number[];
      revision: number;
      encoding: string;
      lineEnding: string;
      hasBom: boolean;
    }>("workbench_read_document", {
      args: { projectId: this.requireProjectId(), relativePath },
    });
    this.revisions.set(relativePath.toLowerCase(), result.revision);
    return new Uint8Array(result.bytes);
  }

  async saveDocument(relativePath: string, bytes: Uint8Array): Promise<number> {
    const key = relativePath.toLowerCase();
    const expectedRevision = this.revisions.get(key) ?? 0;
    const result = await invoke<{ revision: number }>("workbench_save_document", {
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

  private requireProjectId(): string {
    if (!this.projectId) throw new Error("No project is open.");
    return this.projectId;
  }
}
