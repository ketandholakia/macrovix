import { expect, test } from "vitest";
import { MockWorkbenchAdapter } from "./mock-adapter";

test("createProject seeds manifest, lock and starter module", async () => {
  const adapter = new MockWorkbenchAdapter();
  await adapter.createProject("Demo");
  const root = await adapter.listDirectory("");
  const names = root.map((entry) => entry.relativePath).sort();
  expect(names).toContain("macrovix.json");
  expect(names).toContain("macrovix.lock.json");
  expect(names).toContain("src");
  const manifest = new TextDecoder().decode((await adapter.readDocument("macrovix.json")).bytes);
  expect(manifest).toContain('"Demo"');
});

test("readDocument rejects unknown files explicitly", async () => {
  const adapter = new MockWorkbenchAdapter();
  await expect(adapter.readDocument("src/missing.bas")).rejects.toThrow(/not found/i);
});

test("save then read round-trips content; rename and delete update the tree", async () => {
  const adapter = new MockWorkbenchAdapter();
  await adapter.createProject("Demo");
  const bytes = new TextEncoder().encode("Option Explicit\r\n");
  await adapter.saveDocument("src/main.bas", bytes);
  expect(new TextDecoder().decode((await adapter.readDocument("src/main.bas")).bytes)).toBe("Option Explicit\r\n");

  await adapter.rename("src/main.bas", "src/renamed.bas");
  await expect(adapter.readDocument("src/main.bas")).rejects.toThrow(/not found/i);
  expect(new TextDecoder().decode((await adapter.readDocument("src/renamed.bas")).bytes)).toContain("Option Explicit");

  await adapter.delete("src/renamed.bas");
  await expect(adapter.readDocument("src/renamed.bas")).rejects.toThrow(/not found/i);
});

test("listDirectory returns immediate children with correct directory flags", async () => {
  const adapter = new MockWorkbenchAdapter();
  await adapter.createProject("Demo");
  const src = await adapter.listDirectory("src");
  expect(src).toEqual([{ relativePath: "src/main.bas", isDirectory: false }]);
});
