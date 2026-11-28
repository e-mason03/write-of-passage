// The block style dropdown (Phase 2 spec §2.2).
import type { Editor } from "@tiptap/core";
import { flattenLists, listDepth, toggleListKind } from "./extensions/lists";

export type BlockStyle =
  "paragraph" | "h1" | "h2" | "h3" | "quote" | "bullet" | "ordered";

export const BLOCK_STYLES: { value: BlockStyle; label: string }[] = [
  { value: "paragraph", label: "Paragraph" },
  { value: "h1", label: "Heading 1" },
  { value: "h2", label: "Heading 2" },
  { value: "h3", label: "Heading 3" },
  { value: "quote", label: "Quote" },
  { value: "bullet", label: "Bulleted list" },
  { value: "ordered", label: "Numbered list" },
];

export function blockStyleAt(editor: Editor): BlockStyle {
  const { $from } = editor.state.selection;
  for (let d = $from.depth; d > 0; d--) {
    const name = $from.node(d).type.name;
    if (name === "bulletList") return "bullet";
    if (name === "orderedList") return "ordered";
    if (name === "blockquote") return "quote";
  }
  const parent = $from.parent;
  if (parent.type.name === "heading")
    return `h${parent.attrs.level}` as BlockStyle;
  return "paragraph";
}

/** Headings and quotes can't go inside list items, and lists can't go inside quotes. */
export function disabledStyles(editor: Editor): Set<BlockStyle> {
  if (listDepth(editor.state.selection.$from) > 0)
    return new Set(["h1", "h2", "h3", "quote"]);
  if (blockStyleAt(editor) === "quote") return new Set(["bullet", "ordered"]);
  return new Set();
}

export function applyBlockStyle(editor: Editor, style: BlockStyle): void {
  const current = blockStyleAt(editor);
  if (disabledStyles(editor).has(style)) return;
  const chain = () => editor.chain().focus();
  switch (style) {
    case "paragraph":
      if (current === "bullet" || current === "ordered") flattenLists(editor);
      else if (current === "quote") chain().lift("blockquote").run();
      else chain().setParagraph().run();
      return;
    case "h1":
    case "h2":
    case "h3": {
      if (current === "quote") chain().lift("blockquote").run();
      const level = Number(style[1]) as 1 | 2 | 3;
      chain().setHeading({ level }).run();
      return;
    }
    case "quote":
      if (current !== "quote")
        chain().setParagraph().wrapIn("blockquote").run();
      return;
    case "bullet":
    case "ordered": {
      const kind = style === "bullet" ? "bulletList" : "orderedList";
      if (current !== style) toggleListKind(editor, kind);
      editor.commands.focus();
      return;
    }
  }
}
