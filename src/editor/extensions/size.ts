// Inline sizes (plan §3.1): S, L and XL marks relative to the base size.
// Normal is the absence of the mark. Stored as `[text]{.size-lg}`.
import { Mark, mergeAttributes, type Editor } from "@tiptap/core";

export type SizeAttr = "sm" | "lg" | "xl";
export const SIZE_STEPS = ["sm", null, "lg", "xl"] as const;
export type SizeStep = (typeof SIZE_STEPS)[number];

/** The size at the start of the selection. */
export function currentSize(editor: Editor): SizeStep {
  const attrs = editor.getAttributes("size");
  return (attrs.size as SizeAttr | undefined) ?? null;
}

export function setSize(editor: Editor, size: SizeStep): boolean {
  const chain = editor.chain().focus();
  return (
    size ? chain.setMark("size", { size }) : chain.unsetMark("size")
  ).run();
}

/**
 * One step smaller (-1) or larger (+1), from the size at the start of the
 * selection. With nothing selected it sets the size of what's typed next.
 */
export function stepSize(editor: Editor, delta: -1 | 1): boolean {
  const i = SIZE_STEPS.indexOf(currentSize(editor));
  const next = Math.min(SIZE_STEPS.length - 1, Math.max(0, i + delta));
  if (next === i) return true;
  return setSize(editor, SIZE_STEPS[next]);
}

export const Size = Mark.create({
  name: "size",
  addAttributes() {
    return {
      size: {
        default: "lg",
        parseHTML: (el) =>
          (["sm", "lg", "xl"] as const).find((s) =>
            el.classList.contains(`size-${s}`),
          ) ?? null,
        renderHTML: (a) => ({ class: `size-${a.size}` }),
      },
    };
  },
  parseHTML() {
    return [
      {
        tag: "span",
        getAttrs: (el) =>
          ["size-sm", "size-lg", "size-xl"].some((c) =>
            (el as HTMLElement).classList.contains(c),
          )
            ? null
            : false,
      },
    ];
  },
  renderHTML({ HTMLAttributes }) {
    return ["span", mergeAttributes(HTMLAttributes), 0];
  },
  addKeyboardShortcuts() {
    return {
      "Mod-[": () => stepSize(this.editor, -1),
      "Mod-]": () => stepSize(this.editor, 1),
    };
  },
});
