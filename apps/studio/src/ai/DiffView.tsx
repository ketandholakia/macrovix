import { useEffect, useRef } from "react";
import * as monaco from "monaco-editor";
import type { DiffViewProps } from "./AiPanel";

/** Read-only Monaco diff of the file before and after a proposal. */
export function DiffView({ before, after }: DiffViewProps) {
  const container = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!container.current) return;
    const diff = monaco.editor.createDiffEditor(container.current, {
      readOnly: true,
      renderSideBySide: true,
      automaticLayout: true,
    });
    const original = monaco.editor.createModel(before, "plaintext");
    const modified = monaco.editor.createModel(after, "plaintext");
    diff.setModel({ original, modified });
    return () => {
      diff.dispose();
      original.dispose();
      modified.dispose();
    };
  }, [before, after]);
  return <div ref={container} className="conflict-diff" />;
}
