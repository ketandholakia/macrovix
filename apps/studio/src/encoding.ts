/**
 * Encoding-aware text codec for the workbench.
 *
 * Supported encodings mirror the backend contract (`EncodingKind`): utf-8,
 * utf-8-bom, windows-1252 and undetermined. Legacy sources are never silently
 * converted: a document remembers the encoding its bytes were decoded with,
 * and saving re-encodes with the SAME encoding, refusing when a character is
 * not representable (no lossy conversion, no silent normalization). FRX
 * resources never pass through this module (binary handled byte-exactly by
 * the backend).
 */

export type EncodingKind = "utf-8" | "utf-8-bom" | "windows-1252" | "undetermined";
export type LineEndingKind = "lf" | "crlf" | "mixed" | "undetermined";

/** Windows-1252 maps bytes 0x00-0xFF to fixed code points; 0x81/0x8D/0x8F/0x90/0x9D are undefined. */
const WINDOWS_1252_HIGH: readonly (number | undefined)[] = [
  0x20ac, undefined, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030,
  0x0160, 0x2039, 0x0152, undefined, 0x017d, undefined, undefined, 0x2018, 0x2019,
  0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0x02dc, 0x2122, 0x0161, 0x203a, 0x0153,
  undefined, 0x017e, 0x0178,
];

function windows1252ByteToCodePoint(byte: number): number {
  if (byte < 0x80 || byte >= 0xa0) return byte;
  const mapped = WINDOWS_1252_HIGH[byte - 0x80];
  return mapped ?? 0xfffd; // undefined bytes decode as replacement (lossless round-trip impossible)
}

function codePointToWindows1252Byte(codePoint: number): number | undefined {
  if (codePoint <= 0xff && !(codePoint >= 0x80 && codePoint < 0xa0)) return codePoint;
  const index = WINDOWS_1252_HIGH.indexOf(codePoint === 0xfffd ? (NaN as unknown as number) : codePoint);
  if (index >= 0) return 0x80 + index;
  return undefined;
}

export interface DecodeResult {
  text: string;
  /** Characters that decoded to the replacement mark (corrupt or mismatched bytes). */
  replacementCount: number;
}

export interface EncodeResult {
  bytes: Uint8Array;
  /** Characters that have no representation in the target encoding. */
  unrepresentable: string[];
}

/** Decode bytes with an explicit encoding. */
export function decodeBytes(bytes: Uint8Array, encoding: EncodingKind): DecodeResult {
  if (encoding === "utf-8-bom") {
    const withoutBom = bytes.length >= 3 && bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf
      ? bytes.subarray(3)
      : bytes;
    return decodeUtf8(withoutBom);
  }
  if (encoding === "windows-1252") {
    let replacementCount = 0;
    let text = "";
    for (const byte of bytes) {
      const codePoint = windows1252ByteToCodePoint(byte);
      if (codePoint === 0xfffd) replacementCount += 1;
      text += String.fromCodePoint(codePoint);
    }
    return { text, replacementCount };
  }
  if (encoding === "undetermined") {
    // Undetermined: bytes are preserved verbatim; the text view is the lossless
    // latin-1 rendering of every byte so a round-trip re-encode is byte-exact.
    let text = "";
    for (const byte of bytes) text += String.fromCodePoint(byte);
    return { text, replacementCount: 0 };
  }
  return decodeUtf8(bytes);
}

function decodeUtf8(bytes: Uint8Array): DecodeResult {
  const text = new TextDecoder("utf-8", { fatal: false }).decode(bytes);
  let replacementCount = 0;
  for (const character of text) if (character === "\u{FFFD}") replacementCount += 1;
  return { text, replacementCount };
}

/** Encode text with an explicit encoding; refuses unrepresentable characters
 * instead of substituting silently. */
export function encodeText(text: string, encoding: EncodingKind): EncodeResult {
  if (encoding === "utf-8-bom" || encoding === "utf-8") {
    const bytes = new TextEncoder().encode(text);
    return encoding === "utf-8-bom"
      ? { bytes: Uint8Array.from([0xef, 0xbb, 0xbf, ...bytes]), unrepresentable: [] }
      : { bytes, unrepresentable: [] };
  }
  if (encoding === "windows-1252") {
    const unrepresentable: string[] = [];
    const out: number[] = [];
    for (const character of text) {
      const codePoint = character.codePointAt(0) ?? 0;
      const byte = codePointToWindows1252Byte(codePoint);
      if (byte === undefined) {
        if (!unrepresentable.includes(character)) unrepresentable.push(character);
        continue;
      }
      out.push(byte);
    }
    if (unrepresentable.length > 0) return { bytes: new Uint8Array(0), unrepresentable };
    return { bytes: Uint8Array.from(out), unrepresentable: [] };
  }
  if (encoding === "undetermined") {
    // Undetermined bytes round-trip through the latin-1 rendering.
    const unrepresentable: string[] = [];
    const out: number[] = [];
    for (const character of text) {
      const codePoint = character.codePointAt(0) ?? 0;
      if (codePoint > 0xff) {
        if (!unrepresentable.includes(character)) unrepresentable.push(character);
        continue;
      }
      out.push(codePoint);
    }
    if (unrepresentable.length > 0) return { bytes: new Uint8Array(0), unrepresentable };
    return { bytes: Uint8Array.from(out), unrepresentable: [] };
  }
  return { bytes: new TextEncoder().encode(text), unrepresentable: [] };
}

/** Line-ending statistics for a decoded text (backend-equivalent classification). */
export function lineEndingOf(text: string): LineEndingKind {
  const crlf = (text.match(/\r\n/g) ?? []).length;
  const loneLf = (text.match(/(?<!\r)\n/g) ?? []).length;
  const loneCr = (text.match(/\r(?!\n)/g) ?? []).length;
  if (crlf === 0 && loneLf === 0 && loneCr === 0) return "undetermined";
  if (loneLf === 0 && loneCr === 0) return "crlf";
  if (crlf === 0 && loneCr === 0) return "lf";
  return "mixed";
}
