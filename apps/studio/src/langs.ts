/** Language detection and VBA language assets that must stay free of the editor runtime. */

export function languageForPath(path: string): string {
  const lower = path.toLowerCase();
  if (lower.endsWith(".bas") || lower.endsWith(".cls") || lower.endsWith(".frm")) return "vba";
  if (lower.endsWith(".json")) return "json";
  if (lower.endsWith(".md")) return "markdown";
  return "plaintext";
}

/** Basic VBA language configuration for Monaco. */
export const VBA_LANGUAGE_CONFIG = {
  comments: { lineComment: "'" },
  brackets: [
    ["(", ")"],
  ],
  autoClosingPairs: [
    { open: "(", close: ")" },
    { open: "\"", close: "\"" },
  ],
  indentationRules: {
    increaseIndentPattern:
      /^(\s*)(Sub|Function|Property\s+(Get|Let|Set)|If\b.*\bThen\s*$|For\s|Do\b|With\s|Select\s+Case\b)/i,
    decreaseIndentPattern:
      /^(\s*)(End\s+(Sub|Function|Property|If|With)|Next\b|Loop\b|Wend\b|Else\b|ElseIf\b|Case\b)/i,
  },
};

/** VBA monarch tokenizer for syntax highlighting. */
export const VBA_MONARCH_LANGUAGE = {
  defaultToken: "",
  tokenPostfix: ".vba",
  keywords: [
    "Attribute", "Call", "Case", "Const", "Dim", "Do", "Each", "Else", "ElseIf", "End",
    "Exit", "Explicit", "For", "Function", "Get", "GoSub", "GoTo", "If", "Implements",
    "Let", "Loop", "LSet", "Me", "New", "Next", "On", "Option", "Private", "Property",
    "Public", "Put", "RSet", "Resume", "Return", "Select", "Set", "Step", "Stop",
    "Sub", "Then", "To", "Type", "Until", "Wend", "While", "With",
  ],
  builtinTypes: [
    "Boolean", "Byte", "Currency", "Date", "Double", "Integer", "Long", "LongLong",
    "Object", "Single", "String", "Variant",
  ],
  builtinConstants: ["Empty", "False", "Nothing", "Null", "True"],
  operators: [
    "=", ">", "<", ">=", "<=", "<>", "+", "-", "*", "/", "\\", "^", "&", "Like", "Mod", "Not", "And", "Or", "Xor", "Is",
  ],
  symbols: /[=><!\\?:&|+\-*\/^%]+/,
  tokenizer: {
    root: [
      [/'[^\n]*/, "comment"],
      [/"(?:[^"]|"")*"/, "string"],
      [/\b\d+\.\d+\b/, "number.float"],
      [/\b\d+\b/, "number"],
      [/[a-zA-Z_]\w*/, {
        cases: {
          "@keywords": "keyword",
          "@builtinTypes": "type",
          "@builtinConstants": "constant",
          "@default": "identifier",
        },
      }],
      [/@symbols/, "operator"],
      [/[ \t\r\n]+/, ""],
    ],
  },
};
