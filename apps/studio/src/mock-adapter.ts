/**
 * Typed mock adapter for the workbench. Provides in-memory implementations of the
 * project/document services. Every method has the same signature as the
 * production Tauri adapter; used for isolated frontend tests only.
 */
import type { DocumentRead, EncodingKind, LineEndingKind } from "./bridge";
import { lineEndingOf } from "./encoding";

export interface MockFile {
  relativePath: string;
  content: string;
  isDirectory: boolean;
}

export class MockWorkbenchAdapter {
  private files = new Map<string, MockFile>();
  private name = "Untitled Project";

  async createProject(name: string): Promise<void> {
    this.name = name;
    const src: MockFile = { relativePath: "src", content: "", isDirectory: true };
    const manifest: MockFile = {
      relativePath: "macrovix.json",
      content: JSON.stringify({ schemaVersion: 1, name, runtime: "vba", entryPoints: ["src/main.bas"], sourceDirs: ["src"] }, null, 2),
      isDirectory: false,
    };
    const lock: MockFile = {
      relativePath: "macrovix.lock.json",
      content: JSON.stringify({ schemaVersion: 1, dependencies: [] }, null, 2),
      isDirectory: false,
    };
    const main: MockFile = {
      relativePath: "src/main.bas",
      content: "Attribute VB_Name = \"main\"\r\n' New module\r\n",
      isDirectory: false,
    };
    this.files.set("src", src);
    this.files.set("macrovix.json", manifest);
    this.files.set("macrovix.lock.json", lock);
    this.files.set("src/main.bas", main);
  }

  async listDirectory(relativePath: string): Promise<{ relativePath: string; isDirectory: boolean }[]> {
    const prefix = relativePath ? `${relativePath}/` : "";
    const entries = new Map<string, { relativePath: string; isDirectory: boolean }>();
    for (const [key, file] of this.files) {
      if (!key.startsWith(prefix) || key === relativePath) continue;
      const rest = key.slice(prefix.length);
      const firstSegment = rest.split("/")[0];
      const child = `${prefix}${firstSegment}`;
      if (!entries.has(child)) {
        const isDir = rest.includes("/");
        entries.set(child, { relativePath: child, isDirectory: isDir || file.isDirectory });
      }
    }
    return [...entries.values()].sort((a, b) => a.relativePath.localeCompare(b.relativePath));
  }

  async readDocument(relativePath: string): Promise<DocumentRead> {
    const file = this.files.get(relativePath);
    if (!file) throw new Error("File not found.");
    const bytes = new TextEncoder().encode(file.content);
    return {
      bytes,
      revision: "mvxrev-0000000000000000000000000000000000000000000000000000000000000000",
      encoding: "utf-8",
      lineEnding: lineEndingOf(file.content),
    };
  }
  async saveDocument(relativePath: string, bytes: Uint8Array): Promise<void> {
    this.files.set(relativePath, {
      relativePath,
      content: new TextDecoder().decode(bytes),
      isDirectory: false,
    });
  }

  async rename(from: string, to: string): Promise<void> {
    const file = this.files.get(from);
    if (!file) throw new Error("File not found.");
    this.files.delete(from);
    this.files.set(to, { ...file, relativePath: to });
  }

  async delete(relativePath: string): Promise<void> {
    this.files.delete(relativePath);
  }

  get projectName(): string {
    return this.name;
  }
}
