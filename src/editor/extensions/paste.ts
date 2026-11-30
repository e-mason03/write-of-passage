// Paste handling (Phase 2 spec §2.1). HTML goes through the schema, so
// unsupported formatting is dropped and its text kept. Lists are reshaped to
// fit list items first. Ctrl+Shift+V pastes plain text.
import { Extension } from "@tiptap/core";
import { Plugin, PluginKey } from "@tiptap/pm/state";
import { MAX_LIST_DEPTH } from "./lists";

const LIST_TAGS = new Set(["UL", "OL"]);
const BLOCK_TAGS = new Set([
  "P",
  "DIV",
  "H1",
  "H2",
  "H3",
  "H4",
  "H5",
  "H6",
  "BLOCKQUOTE",
  "PRE",
]);

/** Reshapes pasted lists: one paragraph and at most one nested list per item, 4 levels deep. */
export function normalizePastedHTML(html: string): string {
  if (!/<li[\s>]/i.test(html)) return html;
  const doc = new DOMParser().parseFromString(html, "text/html");
  for (const list of [...doc.body.querySelectorAll("ul, ol")]) {
    if (!list.parentElement?.closest("ul, ol")) fixList(list, 1);
  }
  return doc.body.innerHTML;
}

function fixList(list: Element, depth: number) {
  for (const li of [...list.children]) {
    if (li.tagName !== "LI") continue;
    const nested = [...li.children].filter((c) => LIST_TAGS.has(c.tagName));
    nested.forEach((n) => n.remove());
    joinBlocks(li);
    if (!nested.length) continue;
    if (depth >= MAX_LIST_DEPTH) {
      // Too deep: the nested items become siblings at this level.
      let after: Element = li;
      for (const n of nested) {
        fixList(n, depth);
        for (const item of [...n.children]) {
          after.after(item);
          after = item;
        }
      }
      continue;
    }
    const first = nested[0];
    for (const extra of nested.slice(1))
      for (const item of [...extra.children]) first.append(item);
    li.append(first);
    fixList(first, depth + 1);
  }
}

/** Puts all of an item's paragraphs into one, with line breaks between them. */
function joinBlocks(li: Element) {
  const blocks = [...li.children].filter((c) => BLOCK_TAGS.has(c.tagName));
  if (blocks.length < 2) return;
  const p = li.ownerDocument.createElement("p");
  blocks.forEach((b, i) => {
    if (i > 0) p.append(li.ownerDocument.createElement("br"));
    while (b.firstChild) p.append(b.firstChild);
    b.remove();
  });
  li.prepend(p);
}

export const Paste = Extension.create({
  name: "paste",
  addProseMirrorPlugins() {
    let plainNext = false;
    let fallback: ReturnType<typeof setTimeout> | null = null;
    return [
      new Plugin({
        key: new PluginKey("paste"),
        props: {
          transformPastedHTML: normalizePastedHTML,
          handleKeyDown(view, event) {
            if (!(
              event.ctrlKey &&
              event.shiftKey &&
              event.key.toLowerCase() === "v"
            ))
              return false;
            plainNext = true;
            // Some webviews don't fire a paste event for Ctrl+Shift+V.
            fallback = setTimeout(() => {
              if (!plainNext) return;
              plainNext = false;
              navigator.clipboard
                ?.readText()
                .then((text) => text && view.pasteText(text))
                .catch(() => {});
            }, 150);
            return false;
          },
          handlePaste(view, event) {
            if (!plainNext) return false;
            plainNext = false;
            if (fallback) clearTimeout(fallback);
            const text = event.clipboardData?.getData("text/plain") ?? "";
            if (!text) return true;
            view.pasteText(text);
            return true;
          },
        },
      }),
    ];
  },
});
