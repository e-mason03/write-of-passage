// Builds an editor for tests (run them in jsdom). Not used by the app.
import { Editor } from "@tiptap/core";
import type { PMNode } from "../storage/prosemirror";
import { createExtensions, noopOptions, type SchemaOptions } from "./schema";

export type TestEditor = Editor & {
  /** Presses a key the way the keyboard would, e.g. "Tab", "Shift-Tab", "Mod-z". */
  press: (key: string) => boolean;
  /** Types text one character at a time, through the input handlers. */
  type: (text: string) => void;
};

export function makeEditor(
  content: PMNode,
  options: Partial<SchemaOptions> = {},
): TestEditor {
  const editor = new Editor({
    element: document.createElement("div"),
    extensions: createExtensions({ ...noopOptions, ...options }),
    content,
  }) as TestEditor;
  editor.press = (key) => {
    const parts = key.split("-");
    const name = parts.pop() as string;
    const mods = new Set(parts);
    const event = new KeyboardEvent("keydown", {
      key: name,
      ctrlKey: mods.has("Mod") || mods.has("Ctrl"),
      shiftKey: mods.has("Shift"),
      altKey: mods.has("Alt"),
      bubbles: true,
      cancelable: true,
    });
    return (
      editor.view.someProp("handleKeyDown", (f) => f(editor.view, event)) ??
      false
    );
  };
  editor.type = (text) => {
    for (const ch of text) {
      const { from, to } = editor.state.selection;
      const handled = editor.view.someProp("handleTextInput", (f) =>
        f(editor.view, from, to, ch, () =>
          editor.state.tr.insertText(ch, from, to),
        ),
      );
      if (!handled)
        editor.view.dispatch(editor.state.tr.insertText(ch, from, to));
    }
  };
  return editor;
}
