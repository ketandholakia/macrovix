import { describe, expect, test } from "vitest";
import { decodeBytes, encodeText, lineEndingOf, type EncodingKind } from "./encoding";

describe("encoding codec", () => {
  test("utf-8 and BOM round-trip byte-exact", () => {
    const text = "Attribute VB_Name = \"main\"\r\n' Ünïcode ✓\r\n";
    const utf8 = encodeText(text, "utf-8");
    expect(decodeBytes(utf8.bytes, "utf-8").text).toBe(text);
    const bom = encodeText(text, "utf-8-bom");
    expect(bom.bytes[0]).toBe(0xef);
    const bomDecoded = decodeBytes(bom.bytes, "utf-8-bom");
    expect(bomDecoded.text).toBe(text);
  });

  test("windows-1252 round-trips legacy bytes including the smart quote and é", () => {
    const legacy = Uint8Array.from([0x41, 0x72, 0x72, 0x92, 0x74, 0xe9, 0x73, 0x0d, 0x0a]);
    const decoded = decodeBytes(legacy, "windows-1252");
    expect(decoded.text).toBe("Arr’tés\r\n");
    expect(decoded.replacementCount).toBe(0);
    const reEncoded = encodeText(decoded.text, "windows-1252");
    expect(Array.from(reEncoded.bytes)).toEqual(Array.from(legacy));
    expect(reEncoded.unrepresentable).toEqual([]);
  });

  test("windows-1252 refuses unrepresentable characters instead of substituting", () => {
    const result = encodeText("' ünïcödé ✓\r\n", "windows-1252");
    expect(result.unrepresentable).toEqual(["✓"]);
    expect(result.bytes.length).toBe(0);
    // The rest of the text is representable.
    const ok = encodeText("' ünïcödé\r\n", "windows-1252");
    expect(ok.unrepresentable).toEqual([]);
  });

  test("undetermined bytes round-trip byte-exact through the latin-1 view", () => {
    const bytes = Uint8Array.from([0x00, 0x01, 0xea, 0xff, 0x0d, 0x0a]);
    const decoded = decodeBytes(bytes, "undetermined");
    const reEncoded = encodeText(decoded.text, "undetermined");
    expect(Array.from(reEncoded.bytes)).toEqual(Array.from(bytes));
    // A non-latin1 character in an undetermined document is refused on save.
    const impossible = encodeText("é\u{1F600}\r\n", "undetermined");
    expect(impossible.unrepresentable).toEqual(["\u{1F600}"]);
  });

  test("line endings are classified like the backend", () => {
    expect(lineEndingOf("a\r\nb\r\n")).toBe("crlf");
    expect(lineEndingOf("a\nb\n")).toBe("lf");
    expect(lineEndingOf("a\r\nb\nc\r")).toBe("mixed");
    expect(lineEndingOf("plain")).toBe("undetermined");
  });
});
