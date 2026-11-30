// Footnotes (Phase 2 spec §2.1, §2.3): inline references with a stable `fid`,
// and one `footnotes` list at the end of the document. Written for this model
// instead of using `tiptap-footnotes` (see SCRATCH-PAD.md).
import { Node, mergeAttributes, type Editor } from "@tiptap/core";
import { Fragment, type Node as PMNode } from "@tiptap/pm/model";
import {
  Plugin,
  PluginKey,
  TextSelection,
  type EditorState,
  type Transaction,
} from "@tiptap/pm/state";
import { Decoration, DecorationSet } from "@tiptap/pm/view";

export interface FootnoteInfo {
  /** Display number of every footnote, as the serializer will write it. */
  numbers: Map<string, number>;
  /** Ids in number order. */
  order: string[];
  /** Footnotes reached from the body, directly or through other footnotes. */
  referenced: Set<string>;
  /** Every `fid` used by a reference, with or without a footnote. */
  refs: Set<string>;
}

export interface FootnoteState {
  numbers: Map<string, number>;
  decorations: DecorationSet;
  /** Footnotes with text whose last reference was deleted, awaiting a decision. */
  orphans: string[];
}

export const footnoteKey = new PluginKey<FootnoteState>("footnotes");

const SECTION = "footnotes";
const FOOTNOTE = "footnote";
const REF = "footnoteRef";

function section(doc: PMNode): PMNode | null {
  return doc.lastChild?.type.name === SECTION ? doc.lastChild : null;
}

function refsIn(node: PMNode, out: string[]) {
  node.descendants((n) => {
    if (n.type.name === REF) out.push(String(n.attrs.fid));
  });
}

/** Mirrors `footnote_numbers` in src-tauri/src/storage/serialize.rs. */
export function footnoteInfo(
  doc: PMNode,
  extra: Map<string, PMNode> = new Map(),
): FootnoteInfo {
  const list = section(doc);
  const known = new Map<string, PMNode>();
  list?.forEach((f) => {
    if (!known.has(f.attrs.id)) known.set(f.attrs.id, f);
  });
  for (const [id, f] of extra) if (!known.has(id)) known.set(id, f);
  const queue: string[] = [];
  doc.forEach((child) => {
    if (child !== list) refsIn(child, queue);
  });
  const refs = new Set(queue);
  const order: string[] = [];
  const seen = new Set<string>();
  for (let i = 0; i < queue.length; i++) {
    const id = queue[i];
    const f = known.get(id);
    if (f && !seen.has(id)) {
      seen.add(id);
      refsIn(f, queue);
      order.push(id);
    }
  }
  queue.forEach((id) => refs.add(id));
  const referenced = new Set(seen);
  for (const id of known.keys()) {
    if (!seen.has(id)) {
      seen.add(id);
      order.push(id);
    }
  }
  const taken = new Set<string>();
  doc.forEach((child) => {
    if (child.type.name !== "rawBlock") return;
    const text = String(child.attrs.text);
    const end = text.indexOf("]:");
    if (text.startsWith("[^") && end > 0)
      taken.add(text.slice(2, end).toLowerCase());
  });
  const numbers = new Map<string, number>();
  let n = 0;
  for (const id of order) {
    n++;
    while (taken.has(String(n))) n++;
    numbers.set(id, n);
  }
  return { numbers, order, referenced, refs };
}

function decorate(doc: PMNode, info: FootnoteInfo): DecorationSet {
  const decos: Decoration[] = [];
  doc.descendants((node, pos) => {
    if (node.type.name === REF) {
      const n = info.numbers.get(String(node.attrs.fid));
      decos.push(
        Decoration.node(pos, pos + node.nodeSize, {
          "data-n": String(n ?? "?"),
        }),
      );
      return false;
    }
    if (node.type.name === FOOTNOTE) {
      const id = String(node.attrs.id);
      decos.push(
        Decoration.node(pos, pos + node.nodeSize, {
          "data-n": String(info.numbers.get(id) ?? ""),
          class: info.referenced.has(id) ? "" : "unreferenced",
        }),
      );
      return false;
    }
    return !node.isTextblock || node.childCount > 0;
  });
  return DecorationSet.create(doc, decos);
}

/** Keeps the footnotes list in step with the references (see the spec). */
function sync(
  oldState: EditorState,
  state: EditorState,
): { tr: Transaction; orphans: string[] } | null {
  const schema = state.schema;
  const list = section(state.doc);
  const existing = new Map<string, PMNode>();
  list?.forEach((f) => {
    if (!existing.has(f.attrs.id)) existing.set(f.attrs.id, f);
  });
  // A reference with no footnote (pasted from elsewhere) gets an empty one.
  const created = new Map<string, PMNode>();
  const before = footnoteInfo(state.doc);
  for (const fid of before.refs)
    if (!existing.has(fid))
      created.set(fid, schema.nodes[FOOTNOTE].create({ id: fid }));
  const info = created.size ? footnoteInfo(state.doc, created) : before;

  const old = footnoteInfo(oldState.doc);
  const dropped = new Set<string>();
  const orphans: string[] = [];
  for (const id of old.referenced) {
    const f = existing.get(id);
    if (!f || info.referenced.has(id)) continue;
    if (f.content.size === 0) dropped.add(id);
    else orphans.push(id);
  }

  const all = new Map([...existing, ...created]);
  const wanted: PMNode[] = info.order
    .filter((id) => !dropped.has(id) && all.has(id))
    .map((id) => all.get(id) as PMNode);
  // Duplicate ids (from parsing) stay, after the rest.
  const firsts = new Set(existing.values());
  list?.forEach((f) => {
    if (!firsts.has(f)) wanted.push(f);
  });

  const current: PMNode[] = [];
  list?.forEach((f) => current.push(f));
  const same =
    current.length === wanted.length &&
    current.every((f, i) => f === wanted[i]);
  if (same && !orphans.length) return null;
  const tr = state.tr;
  if (!same) {
    const end = state.doc.content.size;
    if (!list) tr.insert(end, schema.nodes[SECTION].create(null, wanted));
    else if (!wanted.length) tr.delete(end - list.nodeSize, end);
    else
      tr.replaceWith(
        end - list.nodeSize + 1,
        end - 1,
        Fragment.fromArray(wanted),
      );
  }
  return { tr, orphans };
}

function footnotePos(doc: PMNode, id: string): number | null {
  const list = section(doc);
  if (!list) return null;
  let pos = doc.content.size - list.nodeSize + 1;
  for (let i = 0; i < list.childCount; i++) {
    const f = list.child(i);
    if (f.attrs.id === id) return pos;
    pos += f.nodeSize;
  }
  return null;
}

function firstRefPos(doc: PMNode, id: string): number | null {
  let found: number | null = null;
  doc.descendants((n, pos) => {
    if (found !== null) return false;
    if (n.type.name === REF && n.attrs.fid === id) found = pos;
  });
  return found;
}

/** Inserts a reference at the cursor and an empty footnote for it, and moves into the footnote. */
export function insertFootnote(editor: Editor): boolean {
  const { state } = editor;
  const id = crypto.randomUUID();
  const schema = state.schema;
  const at = state.selection.to;
  const $at = state.doc.resolve(at);
  if (!$at.parent.inlineContent || $at.parent.type.name === FOOTNOTE)
    return false;
  const tr = state.tr.insert(at, schema.nodes[REF].create({ fid: id }));
  const note = schema.nodes[FOOTNOTE].create({ id });
  const info = footnoteInfo(tr.doc, new Map([[id, note]]));
  const list = section(tr.doc);
  const end = tr.doc.content.size;
  let pos: number;
  if (!list) {
    tr.insert(end, schema.nodes[SECTION].create(null, [note]));
    pos = end + 2;
  } else {
    // Before the first footnote numbered after it.
    const mine = info.numbers.get(id) ?? Infinity;
    pos = end - 1;
    let p = end - list.nodeSize + 1;
    for (let i = 0; i < list.childCount; i++) {
      const f = list.child(i);
      if ((info.numbers.get(f.attrs.id) ?? Infinity) > mine) {
        pos = p;
        break;
      }
      p += f.nodeSize;
    }
    tr.insert(pos, note);
    pos += 1;
  }
  tr.setSelection(TextSelection.create(tr.doc, pos)).scrollIntoView();
  editor.view.dispatch(tr);
  editor.view.focus();
  return true;
}

/** Deletes a footnote and every reference to it. */
export function deleteFootnote(editor: Editor, id: string): void {
  const { state } = editor;
  const tr = state.tr;
  const list = section(state.doc);
  let others = 0;
  list?.forEach((f) => {
    if (f.attrs.id !== id) others++;
  });
  const ranges: [number, number][] = [];
  state.doc.descendants((n, pos) => {
    if (n.type.name === REF && n.attrs.fid === id)
      ranges.push([pos, pos + n.nodeSize]);
    if (n.type.name === FOOTNOTE && n.attrs.id === id && others > 0)
      ranges.push([pos, pos + n.nodeSize]);
  });
  // The list can't be empty, so the last footnote goes with the whole list.
  if (list && others === 0) {
    const end = state.doc.content.size;
    ranges.push([end - list.nodeSize, end]);
  }
  for (const [from, to] of ranges.sort((a, b) => b[0] - a[0]))
    tr.delete(from, to);
  tr.setMeta(footnoteKey, { resolved: [id] });
  editor.view.dispatch(tr);
}

/** Keeps a footnote whose references are gone (it's flagged as unreferenced). */
export function keepFootnote(editor: Editor, id: string): void {
  editor.view.dispatch(
    editor.state.tr.setMeta(footnoteKey, { resolved: [id] }),
  );
}

export function scrollToFootnote(editor: Editor, id: string): void {
  const pos = footnotePos(editor.state.doc, id);
  if (pos === null) return;
  editor
    .chain()
    .setTextSelection(pos + 1)
    .scrollIntoView()
    .focus()
    .run();
}

export function scrollToRef(editor: Editor, id: string): void {
  const pos = firstRefPos(editor.state.doc, id);
  if (pos === null) return;
  editor
    .chain()
    .setTextSelection(pos + 1)
    .scrollIntoView()
    .focus()
    .run();
}

/** Plain text of a footnote, for the reference's tooltip. */
export function footnoteText(doc: PMNode, id: string): string {
  const pos = footnotePos(doc, id);
  return pos === null ? "" : (doc.nodeAt(pos)?.textContent ?? "");
}

const inFootnote = (state: EditorState) =>
  state.selection.$from.parent.type.name === FOOTNOTE;

export const FootnoteRef = Node.create({
  name: REF,
  group: "inline",
  inline: true,
  atom: true,
  selectable: true,
  addAttributes() {
    return {
      fid: {
        default: null,
        parseHTML: (el) => el.getAttribute("data-fid"),
        renderHTML: (a) => ({ "data-fid": a.fid }),
      },
    };
  },
  parseHTML() {
    return [{ tag: "sup[data-fid]" }];
  },
  renderHTML({ HTMLAttributes }) {
    return ["sup", mergeAttributes(HTMLAttributes, { class: "footnote-ref" })];
  },
  addKeyboardShortcuts() {
    return { "Mod-Alt-f": () => insertFootnote(this.editor) };
  },
});

export const Footnotes = Node.create({
  name: SECTION,
  content: `${FOOTNOTE}+`,
  isolating: true,
  selectable: false,
  draggable: false,
  parseHTML() {
    return [{ tag: "section.footnotes" }];
  },
  renderHTML() {
    return [
      "section",
      { class: "footnotes", "aria-label": "Footnotes" },
      ["ol", 0],
    ];
  },
});

export interface FootnoteOptions {
  /** Stops `sync` running, for tests that build odd documents on purpose. */
  syncing: boolean;
}

export const Footnote = Node.create<FootnoteOptions>({
  name: FOOTNOTE,
  content: "inline*",
  isolating: true,
  selectable: false,
  draggable: false,
  addOptions() {
    return { syncing: true };
  },
  addAttributes() {
    return {
      id: {
        default: null,
        parseHTML: (el) => el.getAttribute("data-id"),
        renderHTML: (a) => ({ "data-id": a.id }),
      },
    };
  },
  parseHTML() {
    return [{ tag: "li[data-id]" }];
  },
  renderHTML({ HTMLAttributes }) {
    return ["li", mergeAttributes(HTMLAttributes, { class: "footnote" }), 0];
  },
  addNodeView() {
    return ({ node, editor }) => {
      const dom = document.createElement("li");
      dom.className = "footnote";
      const content = document.createElement("span");
      content.className = "footnote-text";
      const back = document.createElement("button");
      back.type = "button";
      back.className = "footnote-back";
      back.contentEditable = "false";
      back.textContent = "↩";
      back.setAttribute("aria-label", "Back to the reference");
      let id = String(node.attrs.id);
      back.addEventListener("mousedown", (e) => e.preventDefault());
      back.addEventListener("click", () => scrollToRef(editor, id));
      dom.append(content, back);
      return {
        dom,
        contentDOM: content,
        update: (next) => {
          if (next.type.name !== FOOTNOTE) return false;
          id = String(next.attrs.id);
          return true;
        },
        stopEvent: (e) => e.target === back,
        ignoreMutation: (m) => m.target === back || back.contains(m.target),
      };
    };
  },
  addKeyboardShortcuts() {
    const atStart = (s: EditorState) =>
      inFootnote(s) &&
      s.selection.empty &&
      s.selection.$from.parentOffset === 0;
    const atEnd = (s: EditorState) =>
      inFootnote(s) &&
      s.selection.empty &&
      s.selection.$from.parentOffset === s.selection.$from.parent.content.size;
    // A footnote is one paragraph, and merging two would lose an id.
    return {
      Enter: ({ editor }) => inFootnote(editor.state),
      Backspace: ({ editor }) => atStart(editor.state),
      Delete: ({ editor }) => atEnd(editor.state),
    };
  },
  addProseMirrorPlugins() {
    const syncing = this.options.syncing;
    const editor = this.editor;
    return [
      new Plugin<FootnoteState>({
        key: footnoteKey,
        state: {
          init: (_, state) => {
            const info = footnoteInfo(state.doc);
            return {
              numbers: info.numbers,
              decorations: decorate(state.doc, info),
              orphans: [],
            };
          },
          apply: (tr, prev, _old, state) => {
            const meta = tr.getMeta(footnoteKey) as
              { orphans?: string[]; resolved?: string[] } | undefined;
            let orphans = prev.orphans;
            if (meta?.orphans?.length)
              orphans = [...new Set([...orphans, ...meta.orphans])];
            if (meta?.resolved)
              orphans = orphans.filter((id) => !meta.resolved?.includes(id));
            if (!tr.docChanged)
              return orphans === prev.orphans ? prev : { ...prev, orphans };
            const info = footnoteInfo(state.doc);
            orphans = orphans.filter(
              (id) =>
                !info.referenced.has(id) && footnotePos(state.doc, id) !== null,
            );
            return {
              numbers: info.numbers,
              decorations: decorate(state.doc, info),
              orphans,
            };
          },
        },
        props: {
          decorations: (state) => footnoteKey.getState(state)?.decorations,
          handleClickOn: (_view, _pos, node, _nodePos, event) => {
            if (node.type.name !== REF || event.ctrlKey) return false;
            scrollToFootnote(editor, String(node.attrs.fid));
            return true;
          },
        },
        appendTransaction: (trs, oldState, state) => {
          if (!syncing) return null;
          if (!trs.some((tr) => tr.docChanged)) return null;
          // Loading a document isn't an edit.
          if (trs.some((tr) => tr.getMeta("preventUpdate"))) return null;
          const result = sync(oldState, state);
          if (!result) return null;
          if (result.orphans.length)
            result.tr.setMeta(footnoteKey, { orphans: result.orphans });
          return result.tr;
        },
      }),
    ];
  },
});
