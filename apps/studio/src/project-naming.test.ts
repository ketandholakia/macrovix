import { expect, test } from "vitest";
import { createUniquelyNamedProject } from "./project-naming";

test("uses the plain default name when it is free", async () => {
  const result = await createUniquelyNamedProject(async (name) => name, []);
  expect(result).toEqual({ name: "Untitled Project", created: "Untitled Project" });
});

test("skips registered names case-insensitively without calling the broker", async () => {
  const calls: string[] = [];
  const result = await createUniquelyNamedProject(
    async (name) => calls.push(name),
    ["untitled project", "Untitled Project 2"],
  );
  expect(result.name).toBe("Untitled Project 3");
  expect(calls).toEqual(["Untitled Project 3"]);
});

test("retries when the broker reports an unlisted existing project", async () => {
  const result = await createUniquelyNamedProject(async (name) => {
    if (name === "Untitled Project") throw "The document already exists.";
    return name;
  }, []);
  expect(result.name).toBe("Untitled Project 2");
});

test("propagates other failures after a single attempt", async () => {
  let calls = 0;
  await expect(
    createUniquelyNamedProject(async () => {
      calls += 1;
      throw "The workbench write authorization is not active.";
    }, []),
  ).rejects.toBe("The workbench write authorization is not active.");
  expect(calls).toBe(1);
});

test("gives up after a bounded number of collisions", async () => {
  let calls = 0;
  await expect(
    createUniquelyNamedProject(async () => {
      calls += 1;
      throw "The document already exists.";
    }, []),
  ).rejects.toThrow(/No free default project name/);
  expect(calls).toBe(100);
});
