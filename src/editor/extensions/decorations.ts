// View-only decorations: the current block in focus mode (Phase 2 §2.7) and
// the match highlighted after opening a search result (§4.5).
import { Extension } from "@tiptap/core";
import type { Node as PMNode } from "@tiptap/pm/model";
import { Plugin, PluginKey } from "@tiptap/pm/state";
import { Decoration, DecorationSet } from "@tiptap/pm/view";

export const CurrentBlock = Extension.create({
  name: "currentBlock",
  addProseMirrorPlugins() {
    return [
      new Plugin({
        key: new PluginKey("currentBlock"),
        props: {
          decorations(state) {
            const { $head } = state.selection;
            if ($head.depth < 1) return null;
            // The footnotes list counts per footnote, not as one block.
            const depth =
              $head.node(1).type.name === "footnotes" && $head.depth >= 2
                ? 2
                : 1;
            const from = $head.before(depth);
            const node = state.doc.nodeAt(from);
            if (!node) return null;
            return DecorationSet.create(state.doc, [
              Decoration.node(from, from + node.nodeSize, {
                class: "is-current",
              }),
            ]);
          },
        },
      }),
    ];
  },
});

export const searchKey = new PluginKey<DecorationSet>("searchHighlight");

/** Strips accents and case so "Cafe" finds "café". */
function fold(s: string): string {
  return s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}

/** The first place in `doc` where any word of `query` appears, ignoring case and accents. */
export function findFirstMatch(
  doc: PMNode,
  query: string,
): { from: number; to: number } | null {
  const words = query
    .split(/\s+/)
    .map(fold)
    .filter((w) => w.length > 0);
  if (!words.length) return null;
  let found: { from: number; to: number } | null = null;
  doc.descendants((node, pos) => {
    if (found) return false;
    if (!node.isText || !node.text) return true;
    // Fold each character on its own so offsets stay aligned with the text.
    const chars = [...node.text];
    let folded = "";
    const offsets: number[] = [];
    let offset = 0;
    for (const c of chars) {
      const f = fold(c);
      for (let i = 0; i < f.length; i++) offsets.push(offset);
      folded += f;
      offset += c.length;
    }
    offsets.push(offset);
    let best = -1;
    let len = 0;
    for (const w of words) {
      const i = folded.indexOf(w);
      if (i >= 0 && (best < 0 || i < best)) {
        best = i;
        len = w.length;
      }
    }
    if (best >= 0)
      found = { from: pos + offsets[best], to: pos + offsets[best + len] };
    return false;
  });
  return found;
}

export const SearchHighlight = Extension.create({
  name: "searchHighlight",
  addProseMirrorPlugins() {
    return [
      new Plugin<DecorationSet>({
        key: searchKey,
        state: {
          init: () => DecorationSet.empty,
          apply(tr, set) {
            const meta = tr.getMeta(searchKey) as
              { from: number; to: number } | null | undefined;
            if (meta === null) return DecorationSet.empty;
            if (meta)
              return DecorationSet.create(tr.doc, [
                Decoration.inline(meta.from, meta.to, {
                  class: "search-match",
                }),
              ]);
            // The highlight goes once the user edits.
            return tr.docChanged ? DecorationSet.empty : set;
          },
        },
        props: {
          decorations: (state) => searchKey.getState(state),
        },
      }),
    ];
  },
});
