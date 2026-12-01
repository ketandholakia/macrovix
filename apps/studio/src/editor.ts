/**
 * Managed Monaco document model lifecycle: one model per document key,
 * explicit disposal, dirty tracking against the saved snapshot.
 * The registry (not the React effect) owns model lifetime so switching tabs
 * never discards edit state.
 */
import * as monaco from "monaco-editor";
import { VBA_LANGUAGE_CONFIG as _VBA_LANGUAGE_CONFIG, VBA_MONARCH_LANGUAGE as _VBA_MONARCH_LANGUAGE, languageForPath } from "./langs";

export { languageForPath };

// Monaco's Monarch rule tuples are structurally awkward to satisfy from a
// monaco-free module; the runtime shapes match, so the boundary casts once here.
export const VBA_LANGUAGE_CONFIG = _VBA_LANGUAGE_CONFIG as unknown as monaco.languages.LanguageConfiguration;
export const VBA_MONARCH_LANGUAGE = _VBA_MONARCH_LANGUAGE as unknown as monaco.languages.IMonarchLanguage;

export interface DocumentModel {
  model: monaco.editor.ITextModel;
  documentKey: string;
  relativePath: string;
  savedContent: string;
}

export class ModelRegistry {
  private models = new Map<string, DocumentModel>();

  /** Retrieve or create a model for the given document key (case-insensitive).
   * The model's EOL is set from the detected line ending so getValue() preserves
   * CRLF/LF; mixed endings are normalized to LF at model level and the save
   * path refuses to write them (mixed is preserved read-only). */
  getOrCreate(
    documentKey: string,
    relativePath: string,
    content: string,
    lineEnding: "lf" | "crlf" | "mixed" | "undetermined" = "lf",
  ): DocumentModel {
    const key = documentKey.toLowerCase();
    const existing = this.models.get(key);
    if (existing) return existing;
    const model = monaco.editor.createModel(
      content,
      languageForPath(relativePath),
      monaco.Uri.parse(`inmemory://workbench/${relativePath}`),
    );
    if (lineEnding === "crlf") {
      model.setEOL(monaco.editor.EndOfLineSequence.CRLF);
    }
    const entry: DocumentModel = { model, documentKey: key, relativePath, savedContent: content };
    this.models.set(key, entry);
    return entry;
  }

  get(documentKey: string): DocumentModel | undefined {
    return this.models.get(documentKey.toLowerCase());
  }

  /** All live model entries (language markers and iteration). */
  all(): DocumentModel[] {
    return [...this.models.values()];
  }

  dispose(documentKey: string): void {
    const key = documentKey.toLowerCase();
    const entry = this.models.get(key);
    if (entry) {
      entry.model.dispose();
      this.models.delete(key);
    }
  }

  disposeAll(): void {
    for (const entry of this.models.values()) entry.model.dispose();
    this.models.clear();
  }

  /** Mark a model as having unsaved content relative to a nonexistent baseline. */
  markUnsaved(documentKey: string): void {
    const entry = this.models.get(documentKey.toLowerCase());
    if (entry) entry.savedContent = "\u0000<unsaved>";
  }

  isDirty(documentKey: string): boolean {
    const entry = this.models.get(documentKey.toLowerCase());
    if (!entry) return false;
    return entry.model.getValue() !== entry.savedContent;
  }

  markSaved(documentKey: string, content: string): void {
    const entry = this.models.get(documentKey.toLowerCase());
    if (entry) entry.savedContent = content;
  }
}
