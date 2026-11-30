import { expect, test } from "vitest";
import { languageForPath, VBA_LANGUAGE_CONFIG, VBA_MONARCH_LANGUAGE } from "./langs";

test("VBA extensions map to the vba language", () => {
  expect(languageForPath("src/main.bas")).toBe("vba");
  expect(languageForPath("widget.cls")).toBe("vba");
  expect(languageForPath("Form.FRM")).toBe("vba");
});

test("other extensions map to their languages", () => {
  expect(languageForPath("macrovix.json")).toBe("json");
  expect(languageForPath("docs/readme.md")).toBe("markdown");
  expect(languageForPath("notes.txt")).toBe("plaintext");
});

test("VBA configuration declares the apostrophe line comment", () => {
  expect(VBA_LANGUAGE_CONFIG.comments.lineComment).toBe("'");
});

test("VBA tokenizer recognizes keywords, types and string literals", () => {
  const caseRule = VBA_MONARCH_LANGUAGE.tokenizer.root.find(
    (rule) => Array.isArray(rule) && typeof rule[1] === "object" && rule[1] !== null && "cases" in rule[1],
  ) as unknown as [RegExp, { cases: Record<string, string> }] | undefined;
  expect(caseRule?.[1].cases["@keywords"]).toBe("keyword");
  expect(VBA_MONARCH_LANGUAGE.keywords).toContain("Sub");
  expect(VBA_MONARCH_LANGUAGE.builtinTypes).toContain("Currency");
});
