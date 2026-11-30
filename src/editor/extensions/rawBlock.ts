// Raw blocks (Phase 2 spec §2.3): anything the closed format can't hold, kept
// byte for byte. Double-click edits the text; "Convert to paragraph" strips it.
import { Node } from "@tiptap/core";

export interface RawBlockOptions {
  /** Called with the block's position and text when the user asks to convert it. */
  onConvert: (
    pos: number,
    text: string,
    editor: import("@tiptap/core").Editor,
  ) => void;
}

export const RawBlock = Node.create<RawBlockOptions>({
  name: "rawBlock",
  group: "block",
  atom: true,
  selectable: true,
  draggable: false,
  addOptions() {
    return { onConvert: () => {} };
  },
  addAttributes() {
    return {
      text: {
        default: "",
        parseHTML: (el) => el.getAttribute("data-raw") ?? el.textContent ?? "",
        renderHTML: (a) => ({ "data-raw": a.text }),
      },
    };
  },
  parseHTML() {
    return [{ tag: "div[data-raw]" }];
  },
  renderHTML({ HTMLAttributes }) {
    return [
      "div",
      { ...HTMLAttributes, class: "raw-block" },
      ["pre", HTMLAttributes["data-raw"]],
    ];
  },
  addNodeView() {
    const { onConvert } = this.options;
    return ({ node, getPos, editor }) => {
      let current = node;
      const dom = document.createElement("div");
      dom.className = "raw-block";
      dom.contentEditable = "false";
      const bar = document.createElement("div");
      bar.className = "raw-bar";
      const label = document.createElement("span");
      label.textContent = "Unsupported formatting, kept as is";
      const convert = document.createElement("button");
      convert.type = "button";
      convert.textContent = "Convert to paragraph";
      convert.title = "Keeps the words and drops the formatting";
      bar.append(label, convert);
      const pre = document.createElement("pre");
      pre.textContent = node.attrs.text;
      pre.title = "Double-click to edit";
      dom.append(bar, pre);

      let editing: HTMLTextAreaElement | null = null;
      const commit = (save: boolean) => {
        if (!editing) return;
        const text = editing.value;
        editing.replaceWith(pre);
        editing = null;
        const pos = getPos();
        if (!save || typeof pos !== "number" || text === current.attrs.text)
          return;
        editor.view.dispatch(
          editor.state.tr.setNodeAttribute(pos, "text", text),
        );
      };
      pre.addEventListener("dblclick", () => {
        if (!editor.isEditable || editing) return;
        const area = document.createElement("textarea");
        area.className = "raw-edit";
        area.value = current.attrs.text;
        area.rows = Math.max(2, current.attrs.text.split("\n").length);
        area.setAttribute("aria-label", "Raw Markdown");
        area.addEventListener("keydown", (e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            commit(false);
            editor.commands.focus();
          } else if (e.key === "Enter" && e.ctrlKey) {
            e.preventDefault();
            commit(true);
            editor.commands.focus();
          }
        });
        area.addEventListener("blur", () => commit(true));
        pre.replaceWith(area);
        editing = area;
        area.focus();
      });
      convert.addEventListener("click", () => {
        const pos = getPos();
        if (typeof pos === "number") onConvert(pos, current.attrs.text, editor);
      });
      return {
        dom,
        update: (next) => {
          if (next.type.name !== "rawBlock") return false;
          current = next;
          if (!editing) pre.textContent = next.attrs.text;
          return true;
        },
        stopEvent: (e) =>
          e.target !== dom && dom.contains(e.target as globalThis.Node),
        ignoreMutation: () => true,
      };
    };
  },
});

/** Replaces the raw block at `pos` with plain paragraphs. */
export function convertRawBlock(
  editor: import("@tiptap/core").Editor,
  pos: number,
  paragraphs: string[],
): void {
  const node = editor.state.doc.nodeAt(pos);
  if (node?.type.name !== "rawBlock") return;
  const { schema } = editor.state;
  const nodes = (paragraphs.length ? paragraphs : [""]).map((t) =>
    schema.nodes.paragraph.create(null, t ? schema.text(t) : null),
  );
  editor.view.dispatch(
    editor.state.tr.replaceWith(pos, pos + node.nodeSize, nodes),
  );
}
