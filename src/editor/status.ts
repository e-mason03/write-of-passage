// The status bar (Phase 2 spec §2.5): words · characters · pages · save state.
import type { Editor } from "@tiptap/core";
import type { EditorStatus } from "../app/workspace";
import { fromProseMirror, type PMNode } from "../storage/prosemirror";
import { countBlocks } from "../storage/wordcount";
import type { Meta } from "../storage/ast";

const nf = new Intl.NumberFormat("en");
const plural = (n: number, one: string, many: string) =>
  `${nf.format(n)} ${n === 1 ? one : many}`;

const SAVE_TEXT = {
  saved: "Saved",
  unsaved: "Unsaved changes",
  saving: "Saving…",
  error: "Couldn't save — retrying",
  conflict: "Changed on disk",
} as const;

export function statusText(s: EditorStatus, wordsPerPage: number) {
  const words =
    s.selectedWords === null
      ? plural(s.words, "word", "words")
      : `${nf.format(s.selectedWords)} of ${plural(s.words, "word", "words")}`;
  const pages = (s.words / Math.max(1, wordsPerPage)).toFixed(1);
  return {
    words,
    chars: plural(s.chars, "character", "characters"),
    pages: `${pages} pages`,
    save: SAVE_TEXT[s.save.kind],
  };
}

const noMeta = {} as Meta;

/** Live counts with the shared rule from Phase 1 §8. */
export function countEditor(
  editor: Editor,
): Pick<EditorStatus, "words" | "chars" | "selectedWords"> {
  const doc = fromProseMirror(editor.getJSON() as PMNode, noMeta);
  const total = countBlocks(doc.blocks, doc.footnotes);
  const { selection, doc: pm } = editor.state;
  let selectedWords: number | null = null;
  if (!selection.empty) {
    const slice = pm.slice(selection.from, selection.to);
    const json: PMNode = { type: "doc", content: slice.content.toJSON() ?? [] };
    const part = fromProseMirror(json, noMeta);
    selectedWords = countBlocks(part.blocks, part.footnotes).words;
    // A selection inside one block comes back as its inline content.
    if (!part.blocks.length && !part.footnotes.length)
      selectedWords = countBlocks(
        [
          {
            type: "raw",
            text: pm.textBetween(selection.from, selection.to, " ", " "),
          },
        ],
        [],
      ).words;
  }
  return { words: total.words, chars: total.chars, selectedWords };
}
