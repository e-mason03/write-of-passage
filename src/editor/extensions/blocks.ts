// Block nodes of the closed schema (Phase 2 spec §2.1).
import { Node, mergeAttributes } from "@tiptap/core";
import Blockquote from "@tiptap/extension-blockquote";
import Document from "@tiptap/extension-document";
import HardBreak from "@tiptap/extension-hard-break";
import Heading from "@tiptap/extension-heading";
import { liftEmptyBlock, splitBlockAs } from "@tiptap/pm/commands";
import { TextSelection, type EditorState } from "@tiptap/pm/state";

export const Doc = Document.extend({ content: "block+ footnotes?" });

export const Headings = Heading.configure({ levels: [1, 2, 3] });

// Ctrl+Enter opens the link under the cursor, so only Shift+Enter breaks a line.
export const LineBreak = HardBreak.extend({
  addKeyboardShortcuts() {
    return { "Shift-Enter": () => this.editor.commands.setHardBreak() };
  },
});

function quoteDepth(state: EditorState): number | null {
  const { $from } = state.selection;
  for (let d = $from.depth; d > 0; d--)
    if ($from.node(d).type.name === "blockquote") return d;
  return null;
}

export const Quote = Blockquote.extend({
  content: "paragraph+ attribution?",
  addKeyboardShortcuts() {
    return {
      // Splitting would otherwise pick the attribution as the next block.
      Enter: ({ editor }) => {
        const { state } = editor;
        const { $from } = state.selection;
        if ($from.parent.type.name !== "paragraph") return false;
        if ($from.node(-1)?.type.name !== "blockquote") return false;
        if ($from.parent.content.size === 0)
          return liftEmptyBlock(state, editor.view.dispatch);
        return splitBlockAs(() => ({ type: state.schema.nodes.paragraph }))(
          state,
          editor.view.dispatch,
        );
      },
      "Mod-Shift-q": () => this.editor.commands.toggleBlockquote(),
      "Mod-Shift-a": () =>
        addAttribution(this.editor.state, this.editor.view.dispatch),
    };
  },
});

/** Moves into the quote's attribution, adding one if it has none. */
export function addAttribution(
  state: EditorState,
  dispatch?: (tr: import("@tiptap/pm/state").Transaction) => void,
): boolean {
  const depth = quoteDepth(state);
  if (depth === null) return false;
  const { $from } = state.selection;
  const quote = $from.node(depth);
  const end = $from.end(depth);
  if (!dispatch) return true;
  const tr = state.tr;
  if (quote.lastChild?.type.name === "attribution") {
    tr.setSelection(TextSelection.create(tr.doc, end - 1));
  } else {
    tr.insert(end, state.schema.nodes.attribution.create());
    tr.setSelection(TextSelection.create(tr.doc, end + 1));
  }
  dispatch(tr.scrollIntoView());
  return true;
}

/** The "— Name" line that ends a quote. */
export const Attribution = Node.create({
  name: "attribution",
  content: "inline*",
  defining: true,
  parseHTML() {
    return [{ tag: "footer" }, { tag: "p.attribution" }];
  },
  renderHTML({ HTMLAttributes }) {
    return [
      "footer",
      mergeAttributes(HTMLAttributes, { class: "attribution" }),
      0,
    ];
  },
  addKeyboardShortcuts() {
    return {
      // Enter in the attribution ends the quote.
      Enter: ({ editor }) => {
        const { $from } = editor.state.selection;
        if ($from.parent.type.name !== "attribution") return false;
        const after = $from.after($from.depth - 1);
        const tr = editor.state.tr.insert(
          after,
          editor.state.schema.nodes.paragraph.create(),
        );
        tr.setSelection(TextSelection.create(tr.doc, after + 1));
        editor.view.dispatch(tr.scrollIntoView());
        return true;
      },
      // Backspace in an empty attribution removes it.
      Backspace: ({ editor }) => {
        const { $from, empty } = editor.state.selection;
        if (!empty || $from.parent.type.name !== "attribution") return false;
        if ($from.parent.content.size > 0) return false;
        const tr = editor.state.tr.delete($from.before(), $from.after());
        tr.setSelection(TextSelection.near(tr.doc.resolve($from.before()), -1));
        editor.view.dispatch(tr);
        return true;
      },
    };
  },
});
