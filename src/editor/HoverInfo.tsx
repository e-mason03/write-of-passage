// Tooltips over the document: a footnote's text on its reference (hover or
// selection), and a link's URL after 500 ms (Phase 2 spec §2.3).
import { NodeSelection } from "@tiptap/pm/state";
import { useEditorState, type Editor } from "@tiptap/react";
import { useEffect, useState } from "react";
import { footnoteText } from "./extensions/footnotes";

const LINK_DELAY_MS = 500;

interface Tip {
  text: string;
  left: number;
  top: number;
}

export function HoverInfo({
  editor,
  container,
}: {
  editor: Editor;
  container: HTMLElement | null;
}) {
  const [hover, setHover] = useState<Tip | null>(null);

  const selected = useEditorState({
    editor,
    selector: ({ editor: e }) => {
      const sel = e.state.selection;
      if (
        !(sel instanceof NodeSelection) ||
        sel.node.type.name !== "footnoteRef"
      )
        return null;
      return { fid: String(sel.node.attrs.fid), pos: sel.from };
    },
  });

  useEffect(() => {
    const dom = editor.view.dom as HTMLElement;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const place = (el: Element, text: string): Tip | null => {
      if (!container) return null;
      const r = el.getBoundingClientRect();
      const c = container.getBoundingClientRect();
      return {
        text,
        left: r.left - c.left + container.scrollLeft,
        top: r.bottom - c.top + container.scrollTop + 4,
      };
    };
    const over = (e: MouseEvent) => {
      const target = e.target as HTMLElement;
      const ref = target.closest("sup.footnote-ref");
      if (timer) clearTimeout(timer);
      if (ref) {
        const text = footnoteText(
          editor.state.doc,
          ref.getAttribute("data-fid") ?? "",
        );
        setHover(place(ref, text || "(empty footnote)"));
        return;
      }
      const a = target.closest("a[href]");
      if (a) {
        timer = setTimeout(
          () => setHover(place(a, a.getAttribute("href") ?? "")),
          LINK_DELAY_MS,
        );
        return;
      }
      setHover(null);
    };
    const out = () => {
      if (timer) clearTimeout(timer);
      setHover(null);
    };
    dom.addEventListener("mouseover", over);
    dom.addEventListener("mouseleave", out);
    return () => {
      if (timer) clearTimeout(timer);
      dom.removeEventListener("mouseover", over);
      dom.removeEventListener("mouseleave", out);
    };
  }, [editor, container]);

  let tip = hover;
  if (!tip && selected && container) {
    const el = editor.view.nodeDOM(selected.pos);
    if (el instanceof Element) {
      const r = el.getBoundingClientRect();
      const c = container.getBoundingClientRect();
      tip = {
        text:
          footnoteText(editor.state.doc, selected.fid) || "(empty footnote)",
        left: r.left - c.left + container.scrollLeft,
        top: r.bottom - c.top + container.scrollTop + 4,
      };
    }
  }
  if (!tip) return null;
  return (
    <div
      className="tooltip"
      role="tooltip"
      style={{ left: tip.left, top: tip.top }}
    >
      {tip.text}
    </div>
  );
}
