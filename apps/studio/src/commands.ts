/**
 * Centralized typed command registry. Every user-facing action is a stable
 * command identifier with display metadata, enablement conditions and menu
 * availability. The palette, application menus and context menus all render
 * from this single source; frontend availability never substitutes for
 * backend authorization (mutations still go through the authorized commands).
 */

export interface WorkbenchActions {
  /** A project is open (workspace awareness). */
  hasProject: () => boolean;
  /** A document is open in the active editor group. */
  hasActiveDocument: () => boolean;
  /** Unsaved content exists somewhere. */
  hasDirtyDocuments: () => boolean;
  /** The set of open document relative paths (for per-document commands). */
  openDocuments: () => { documentKey: string; relativePath: string }[];
  run: (action: string, argument?: string) => void | Promise<void>;
}

export type CommandMenu =
  | "application"
  | "explorerContext"
  | "tabContext";

export interface WorkbenchCommand {
  /** Stable identifier; never renamed (tests and menus depend on it). */
  readonly id: string;
  readonly title: string;
  readonly category: string;
  /** Display shortcut (the actual keymap lives with the key handler). */
  readonly shortcut?: string;
  readonly menus: readonly CommandMenu[];
  /** Enablement conditions; disabled commands are visible but refused. */
  enabled: (actions: WorkbenchActions) => boolean;
  /** Argument is only used by per-document commands (documentKey). */
  execute: (actions: WorkbenchActions, argument?: string) => void | Promise<void>;
}

export const COMMANDS: readonly WorkbenchCommand[] = [
  {
    id: "workbench.project.create",
    title: "New Project",
    category: "File",
    menus: ["application"],
    enabled: () => true,
    execute: (actions) => void actions.run("createProject"),
  },
  {
    id: "workbench.document.newFile",
    title: "New Source File",
    category: "File",
    menus: ["application", "explorerContext"],
    enabled: (actions) => actions.hasProject(),
    execute: (actions) => void actions.run("focusNewFile"),
  },
  {
    id: "workbench.document.save",
    title: "Save Active Document",
    category: "File",
    shortcut: "Ctrl+S",
    menus: ["application"],
    enabled: (actions) => actions.hasActiveDocument(),
    execute: (actions) => void actions.run("saveActive"),
  },
  {
    id: "workbench.document.close",
    title: "Close Document",
    category: "File",
    menus: ["tabContext"],
    enabled: (actions) => actions.hasActiveDocument(),
    execute: (actions, argument) => void actions.run("closeTab", argument),
  },
  {
    id: "workbench.document.delete",
    title: "Delete File…",
    category: "File",
    menus: ["explorerContext"],
    enabled: (actions) => actions.hasProject(),
    execute: (actions, argument) => void actions.run("deleteFile", argument),
  },
  {
    id: "workbench.document.rename",
    title: "Rename or Move File…",
    category: "File",
    menus: ["explorerContext", "tabContext"],
    enabled: (actions) => actions.hasProject(),
    execute: (actions, argument) => void actions.run("renameFile", argument),
  },
  {
    id: "workbench.view.explorer",
    title: "Show Explorer",
    category: "View",
    menus: ["application"],
    enabled: () => true,
    execute: (actions) => void actions.run("showView", "explorer"),
  },
  {
    id: "workbench.view.search",
    title: "Show Search",
    category: "View",
    menus: ["application"],
    enabled: () => true,
    execute: (actions) => void actions.run("showView", "search"),
  },
  {
    id: "workbench.view.settings",
    title: "Show Settings",
    category: "View",
    menus: ["application"],
    enabled: () => true,
    execute: (actions) => void actions.run("showView", "settings"),
  },
  {
    id: "workbench.view.welcome",
    title: "Show Welcome",
    category: "View",
    menus: ["application"],
    enabled: () => true,
    execute: (actions) => void actions.run("showView", "welcome"),
  },
  {
    id: "workbench.view.apiBrowser",
    title: "Show API Browser and Static Inspector",
    category: "View",
    menus: ["application"],
    enabled: () => true,
    execute: (actions) => void actions.run("showView", "api"),
  },
  {
    id: "workbench.view.recovery",
    title: "Show Recovery",
    category: "View",
    menus: ["application"],
    enabled: () => true,
    execute: (actions) => void actions.run("showView", "recovery"),
  },
  {
    id: "workbench.view.splitRight",
    title: "Split Editor Right",
    category: "View",
    shortcut: "Ctrl+\\",
    menus: ["application", "tabContext"],
    enabled: (actions) => actions.hasActiveDocument(),
    execute: (actions) => void actions.run("splitEditor", "row"),
  },
  {
    id: "workbench.view.splitDown",
    title: "Split Editor Down",
    category: "View",
    menus: ["application", "tabContext"],
    enabled: (actions) => actions.hasActiveDocument(),
    execute: (actions) => void actions.run("splitEditor", "column"),
  },
  {
    id: "workbench.view.closeGroup",
    title: "Close Editor Group",
    category: "View",
    menus: ["application", "tabContext"],
    enabled: (actions) => actions.hasActiveDocument(),
    execute: (actions) => void actions.run("closeGroup"),
  },
  {
    id: "workbench.view.moveTabToOtherGroup",
    title: "Move Document to Next Group",
    category: "View",
    menus: ["tabContext"],
    enabled: (actions) => actions.hasActiveDocument(),
    execute: (actions, argument) => void actions.run("moveTabToOtherGroup", argument),
  },
  {
    id: "workbench.search.focus",
    title: "Find in Workspace",
    category: "Edit",
    menus: ["application"],
    enabled: () => true,
    execute: (actions) => void actions.run("showView", "search"),
  },
  {
    id: "workbench.document.revealInExplorer",
    title: "Reveal in Explorer",
    category: "View",
    menus: ["tabContext"],
    enabled: (actions) => actions.hasActiveDocument(),
    execute: (actions) => void actions.run("showView", "explorer"),
  },
];

export const COMMAND_IDS = COMMANDS.map((command) => command.id);

/** Registry lookup; unknown identifiers are refused explicitly. */
export function getCommand(id: string): WorkbenchCommand {
  const command = COMMANDS.find((entry) => entry.id === id);
  if (!command) throw new Error(`Unknown command: ${id}`);
  return command;
}

/** All commands available in a menu, in registry order. */
export function commandsForMenu(menu: CommandMenu): WorkbenchCommand[] {
  return COMMANDS.filter((command) => command.menus.includes(menu));
}

/** Palette search: case-insensitive word-wise match over "category: title"
 * (every query word must appear, in any position). */
export function searchCommands(query: string): WorkbenchCommand[] {
  const words = query.trim().toLowerCase().split(/\s+/).filter((word) => word.length > 0);
  if (words.length === 0) return [...COMMANDS];
  return COMMANDS.filter((command) => {
    const haystack = `${command.category}: ${command.title}`.toLowerCase();
    return words.every((word) => haystack.includes(word));
  });
}
