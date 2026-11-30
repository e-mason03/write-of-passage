// Lists (Phase 2 spec §2.4): up to 4 levels, Tab and Shift+Tab inside lists
// only, and adjacent lists of the same kind merged, as Phase 1 does on save.
import { Extension, type Editor } from "@tiptap/core";
import {
  BulletList,
  ListItem,
  ListKeymap,
  OrderedList,
} from "@tiptap/extension-list";
import type { Node as PMNode, ResolvedPos } from "@tiptap/pm/model";
import { joinTextblockBackward } from "@tiptap/pm/commands";
import { liftListItem, sinkListItem } from "@tiptap/pm/schema-list";
import {
  Plugin,
  PluginKey,
  TextSelection,
  type EditorState,
  type Transaction,
} from "@tiptap/pm/state";

export const MAX_LIST_DEPTH = 4;
const LISTS = new Set(["bulletList", "orderedList"]);

/** How many list items `$pos` is inside. */
export function listDepth($pos: ResolvedPos): number {
  let n = 0;
  for (let d = $pos.depth; d > 0; d--)
    if ($pos.node(d).type.name === "listItem") n++;
  return n;
}

/** Levels of nested lists below an item (0 for an item with no sublist). */
function subtreeDepth(item: PMNode): number {
  let deepest = 0;
  item.forEach((child) => {
    if (!LISTS.has(child.type.name)) return;
    child.forEach((sub) => {
      deepest = Math.max(deepest, 1 + subtreeDepth(sub));
    });
  });
  return deepest;
}

function itemAt($pos: ResolvedPos): PMNode | null {
  for (let d = $pos.depth; d > 0; d--)
    if ($pos.node(d).type.name === "listItem") return $pos.node(d);
  return null;
}

export interface ListOptions {
  /** Called when Tab would nest deeper than 4 levels. */
  onDepthLimit: () => void;
}

/** Joins every pair of neighbouring lists of the same kind, at any level. */
export function mergeAdjacentLists(state: EditorState): Transaction | null {
  const joins: number[] = [];
  const scan = (node: PMNode, start: number) => {
    let offset = start;
    for (let i = 0; i + 1 < node.childCount; i++) {
      const a = node.child(i);
      offset += a.nodeSize;
      const b = node.child(i + 1);
      if (LISTS.has(a.type.name) && a.type === b.type) joins.push(offset);
    }
  };
  scan(state.doc, 0);
  state.doc.descendants((node, pos) => {
    if (node.isTextblock) return false;
    scan(node, pos + 1);
    return true;
  });
  if (!joins.length) return null;
  const tr = state.tr;
  for (const pos of joins.sort((x, y) => y - x)) tr.join(pos);
  return tr.docChanged ? tr : null;
}

export type ListKind = "bulletList" | "orderedList";

/** The innermost list around `$pos`. */
function listAround($pos: ResolvedPos): PMNode | null {
  for (let d = $pos.depth; d > 0; d--)
    if (LISTS.has($pos.node(d).type.name)) return $pos.node(d);
  return null;
}

/**
 * Bulleted or Numbered list from the block menu or shortcut. Outside a list it
 * makes one item per selected paragraph or heading; in a list of the other kind
 * it changes the kind; in a list of this kind it turns the items back into paragraphs.
 */
export function toggleListKind(editor: Editor, kind: ListKind): boolean {
  const { state } = editor;
  const { $from, $to, from, to } = state.selection;
  const around = listAround($from);
  if (around && listAround($to)) {
    if (around.type.name === kind) return flattenLists(editor);
    return kind === "bulletList"
      ? editor.commands.toggleBulletList()
      : editor.commands.toggleOrderedList();
  }
  const { schema } = state;
  const blocks: { pos: number; node: PMNode }[] = [];
  state.doc.nodesBetween(from, to, (node, pos, parent) => {
    if (parent !== state.doc) return false;
    if (node.type.name === "paragraph" || node.type.name === "heading")
      blocks.push({ pos, node });
    return false;
  });
  if (!blocks.length) return false;
  const tr = state.tr;
  for (const { pos, node } of blocks.reverse()) {
    if (node.type.name === "heading")
      tr.setNodeMarkup(pos, schema.nodes.paragraph);
    const $start = tr.doc.resolve(pos + 1);
    const range = $start.blockRange();
    if (!range) continue;
    tr.wrap(range, [
      { type: schema.nodes[kind] },
      { type: schema.nodes.listItem },
    ]);
  }
  editor.view.dispatch(tr.scrollIntoView());
  return true;
}

/** Backspace at the start of an item: join it to the line before, or lift it if it's first. */
function backspaceInItem(editor: Editor): boolean {
  const { state } = editor;
  const { $from, empty } = state.selection;
  if (!empty || $from.parentOffset > 0 || !listDepth($from)) return false;
  const itemDepth = $from.depth - 1;
  const item = $from.node(itemDepth);
  if (item.type.name !== "listItem" || $from.index(itemDepth) !== 0)
    return false;
  const itemType = state.schema.nodes.listItem;
  const first = $from.index(itemDepth - 1) === 0;
  if (first || item.childCount > 1)
    return liftListItem(itemType)(state, editor.view.dispatch);
  return joinTextblockBackward(state, editor.view.dispatch);
}

/**
 * Turns the selected list items into paragraphs, flattening any nesting. Items
 * are lifted one at a time: lifting several at once merges them into one item
 * first, which list items with a single paragraph can't hold. One undo step.
 */
export function flattenLists(editor: Editor): boolean {
  const itemType = editor.schema.nodes.listItem;
  const { from, to } = editor.state.selection;
  let positions: number[] = [];
  editor.state.doc.nodesBetween(from, to, (node, pos) => {
    if (
      node.type.name === "paragraph" &&
      listDepth(editor.state.doc.resolve(pos + 1))
    )
      positions.push(pos + 1);
  });
  const tr = editor.state.tr;
  let state = editor.state;
  for (let guard = 0; guard < 500; guard++) {
    const doc = state.doc;
    const inList = positions.filter((p) => listDepth(doc.resolve(p)) > 0);
    if (!inList.length) break;
    // Outermost first, so nested items come up with their parents.
    const target = inList.reduce((a, b) =>
      listDepth(doc.resolve(b)) < listDepth(doc.resolve(a)) ? b : a,
    );
    const at = state.apply(
      state.tr.setSelection(TextSelection.create(doc, target)),
    );
    let step: Transaction | null = null;
    liftListItem(itemType)(at, (t) => (step = t));
    if (!step) break;
    const done: Transaction = step;
    done.steps.forEach((s) => tr.step(s));
    positions = positions.map((p) => done.mapping.map(p));
    state = at.apply(done);
  }
  if (!tr.docChanged) return false;
  tr.setSelection(
    TextSelection.create(tr.doc, tr.mapping.map(from), tr.mapping.map(to)),
  );
  editor.view.dispatch(tr.scrollIntoView());
  return true;
}

export const Lists = Extension.create<ListOptions>({
  name: "lists",
  addOptions() {
    return { onDepthLimit: () => {} };
  },
  addExtensions() {
    const onDepthLimit = () => this.options.onDepthLimit();
    return [
      BulletList.extend({
        addKeyboardShortcuts() {
          return {
            "Mod-Shift-8": () => toggleListKind(this.editor, "bulletList"),
          };
        },
      }),
      OrderedList.extend({
        // Only `start`: the AST has no other list attributes.
        addAttributes() {
          return {
            start: {
              default: 1,
              parseHTML: (el) => {
                const n = parseInt(el.getAttribute("start") ?? "1", 10);
                return Number.isFinite(n) && n >= 0 ? n : 1;
              },
              renderHTML: (a) => (a.start === 1 ? {} : { start: a.start }),
            },
          };
        },
        addKeyboardShortcuts() {
          return {
            "Mod-Shift-7": () => toggleListKind(this.editor, "orderedList"),
          };
        },
      }),
      ListItem.extend({
        content: "paragraph (bulletList | orderedList)?",
        addKeyboardShortcuts() {
          const type = this.type;
          return {
            Enter: () => this.editor.commands.splitListItem(type.name),
            Backspace: ({ editor }) => backspaceInItem(editor),
            Tab: ({ editor }) => {
              const { $from } = editor.state.selection;
              const depth = listDepth($from);
              if (!depth) return false;
              const item = itemAt($from);
              if (
                depth + 1 + (item ? subtreeDepth(item) : 0) >
                MAX_LIST_DEPTH
              ) {
                onDepthLimit();
                return true;
              }
              sinkListItem(type)(editor.state, editor.view.dispatch);
              // Inside a list, Tab never leaves the editor.
              return true;
            },
            "Shift-Tab": ({ editor }) => {
              if (!listDepth(editor.state.selection.$from)) return false;
              liftListItem(type)(editor.state, editor.view.dispatch);
              return true;
            },
          };
        },
      }),
      // Only its Delete handling: Backspace is `backspaceInItem` above.
      ListKeymap.extend({
        addKeyboardShortcuts() {
          const all = this.parent?.() ?? {};
          return { Delete: all.Delete, "Mod-Delete": all["Mod-Delete"] };
        },
      }).configure({
        listTypes: [
          { itemName: "listItem", wrapperNames: ["bulletList", "orderedList"] },
        ],
      }),
    ];
  },
  addProseMirrorPlugins() {
    return [
      new Plugin({
        key: new PluginKey("mergeLists"),
        appendTransaction: (trs, _old, state) => {
          if (!trs.some((t) => t.docChanged)) return null;
          if (trs.some((t) => t.getMeta("preventUpdate"))) return null;
          return mergeAdjacentLists(state);
        },
      }),
    ];
  },
});
