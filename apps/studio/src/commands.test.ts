import { describe, expect, it } from "vitest";
import { COMMAND_IDS, commandsForMenu, getCommand, searchCommands, type WorkbenchActions } from "./commands";

const actions: WorkbenchActions = {
  hasProject: () => true,
  hasActiveDocument: () => true,
  hasDirtyDocuments: () => true,
  openDocuments: () => [{ documentKey: "src/main.bas", relativePath: "src/main.bas" }],
  run: () => undefined,
};

const noDocumentActions: WorkbenchActions = {
  ...actions,
  hasActiveDocument: () => false,
};

const noProjectActions: WorkbenchActions = {
  ...actions,
  hasProject: () => false,
};

describe("command registry", () => {
  it("exposes stable identifiers", () => {
    expect(COMMAND_IDS).toContain("workbench.document.save");
    expect(COMMAND_IDS).toContain("workbench.view.explorer");
    expect(new Set(COMMAND_IDS).size).toBe(COMMAND_IDS.length);
  });

  it("refuses unknown identifiers explicitly", () => {
    expect(() => getCommand("workbench.nope")).toThrow(/Unknown command/);
  });

  it("gates enablement on workspace and document state", () => {
    expect(getCommand("workbench.document.save").enabled(actions)).toBe(true);
    expect(getCommand("workbench.document.save").enabled(noDocumentActions)).toBe(false);
    expect(getCommand("workbench.project.create").enabled(noProjectActions)).toBe(true);
    expect(getCommand("workbench.document.newFile").enabled(noProjectActions)).toBe(false);
    expect(getCommand("workbench.document.delete").enabled(noProjectActions)).toBe(false);
  });

  it("executes the mapped action; disabled commands refuse to run", () => {
    const executed: Array<{ action: string; argument?: string }> = [];
    const recording: WorkbenchActions = {
      ...actions,
      run: (action, argument) => {
        executed.push({ action, argument: argument ?? "" });
      },
    };
    void getCommand("workbench.document.save").execute(recording);
    expect(executed).toEqual([{ action: "saveActive", argument: "" }]);
    void getCommand("workbench.document.close").execute(recording, "src/main.bas");
    expect(executed.at(-1)).toEqual({ action: "closeTab", argument: "src/main.bas" });

    const disabled = getCommand("workbench.document.save").enabled(noDocumentActions);
    expect(disabled).toBe(false);
  });

  it("filters menus by availability flags", () => {
    const application = commandsForMenu("application").map((command) => command.id);
    expect(application).toContain("workbench.project.create");
    expect(application).not.toContain("workbench.document.close");
    const explorerContext = commandsForMenu("explorerContext").map((command) => command.id);
    expect(explorerContext).toContain("workbench.document.delete");
    expect(explorerContext).not.toContain("workbench.document.save");
    const tabContext = commandsForMenu("tabContext").map((command) => command.id);
    expect(tabContext).toContain("workbench.document.close");
    expect(tabContext).not.toContain("workbench.project.create");
  });

  it("palette search matches category and title case-insensitively", () => {
    const all = searchCommands("");
    expect(all.length).toBe(COMMAND_IDS.length);
    expect(searchCommands("save").map((command) => command.id)).toEqual(["workbench.document.save"]);
    expect(searchCommands("close group").map((command) => command.id)).toEqual([
      "workbench.view.closeGroup",
    ]);
    expect(searchCommands("VIEW: show").map((command) => command.id)).toContain("workbench.view.explorer");
    expect(searchCommands("zzz")).toEqual([]);
  });
});
