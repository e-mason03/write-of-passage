// Links (Phase 2 spec §2.4). Only absolute http, https and mailto URLs. A
// plain click places the cursor; Ctrl+click and Ctrl+Enter open the link.
import { Extension, getMarkRange, type Editor } from "@tiptap/core";
import Link from "@tiptap/extension-link";
import { closeHistory } from "@tiptap/pm/history";
import { Plugin, PluginKey, type EditorState } from "@tiptap/pm/state";
import { findAutolink, isValidHref } from "../links";

export const SafeLink = Link.extend({
  // Typing at the end of a link doesn't extend it.
  inclusive: () => false,
}).configure({
  openOnClick: false,
  enableClickSelection: false,
  autolink: false,
  linkOnPaste: true,
  defaultProtocol: "https",
  protocols: [],
  isAllowedUri: (url) => isValidHref(url),
  shouldAutoLink: (url) => isValidHref(url),
  HTMLAttributes: { rel: null, target: null, class: null },
});

/** The link around the cursor or selection start, if any. */
export function linkAt(
  state: EditorState,
  pos = state.selection.from,
): { href: string; from: number; to: number } | null {
  const type = state.schema.marks.link;
  const $pos = state.doc.resolve(pos);
  const mark =
    type.isInSet($pos.marks()) ??
    type.isInSet($pos.nodeAfter?.marks ?? []) ??
    null;
  if (!mark) return null;
  const range =
    getMarkRange($pos, type, mark.attrs) ??
    getMarkRange(state.doc.resolve(pos + 1), type, mark.attrs);
  if (!range) return null;
  return { href: String(mark.attrs.href), ...range };
}

const TRIGGERS = /^[\s,;!?]$/;

export interface LinkBehaviourOptions {
  autolink: () => boolean;
  open: (href: string) => void;
}

/** Automatic linking, and opening links with Ctrl+click and Ctrl+Enter. */
export const LinkBehaviour = Extension.create<LinkBehaviourOptions>({
  name: "linkBehaviour",
  addOptions() {
    return { autolink: () => true, open: () => {} };
  },
  addKeyboardShortcuts() {
    return {
      "Mod-Enter": ({ editor }) => openLinkAtCursor(editor, this.options.open),
    };
  },
  addProseMirrorPlugins() {
    const { autolink, open } = this.options;
    return [
      new Plugin({
        key: new PluginKey("linkBehaviour"),
        props: {
          handleTextInput(view, from, to, text) {
            if (!TRIGGERS.test(text) || !autolink()) return false;
            const $from = view.state.doc.resolve(from);
            if (!$from.parent.inlineContent || from !== to) return false;
            const before = $from.parent.textBetween(
              0,
              $from.parentOffset,
              undefined,
              "￼",
            );
            const found = findAutolink(before);
            if (!found) return false;
            const start = from - before.length + found.start;
            const end = from - before.length + found.end;
            const type = view.state.schema.marks.link;
            if (view.state.doc.rangeHasMark(start, end, type)) return false;
            view.dispatch(view.state.tr.insertText(text, from, to));
            // A step of its own, so Ctrl+Z straight away undoes only the linking.
            view.dispatch(
              closeHistory(view.state.tr).addMark(
                start,
                end,
                type.create({ href: found.href }),
              ),
            );
            return true;
          },
          handleClick(view, pos, event) {
            if (!event.ctrlKey || event.button !== 0) return false;
            const link = linkAt(view.state, pos);
            if (!link) return false;
            event.preventDefault();
            open(link.href);
            return true;
          },
          handleDOMEvents: {
            // The webview must never follow a link itself.
            click: (_view, event) => {
              if ((event.target as HTMLElement | null)?.closest?.("a"))
                event.preventDefault();
              return false;
            },
          },
        },
      }),
    ];
  },
});

export function openLinkAtCursor(
  editor: Editor,
  open: (href: string) => void,
): boolean {
  const link = linkAt(editor.state);
  if (!link) return false;
  open(link.href);
  return true;
}
