import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (command: string, args: unknown) => invoke(command, args),
}));

import { ProductionWorkbenchAdapter } from "./workbench-api";

describe("read-only Git adapter", () => {
  beforeEach(() => invoke.mockReset());

  it("sends only the registered project identity to the two approved commands", async () => {
    const adapter = new ProductionWorkbenchAdapter();
    invoke.mockResolvedValueOnce({
      projectId: "project-a",
      name: "Project A",
      manifestPath: "projects/a/macrovix.json",
    });
    await adapter.createProject("Project A");
    const status = [{ relativePath: "src/main.bas", indexStatus: "M", worktreeStatus: " " }];
    const diff = { staged: "staged patch", unstaged: "unstaged patch" };
    invoke.mockResolvedValueOnce(status).mockResolvedValueOnce(diff);

    await expect(adapter.gitStatus()).resolves.toEqual(status);
    await expect(adapter.gitDiff()).resolves.toEqual(diff);
    expect(invoke.mock.calls.slice(1)).toEqual([
      ["git_status", { args: { projectId: "project-a" } }],
      ["git_diff", { args: { projectId: "project-a", selectedPaths: [] } }],
    ]);
  });
});
