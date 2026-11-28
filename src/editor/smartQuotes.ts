// Smart quotes (Phase 2 spec §2.1): typed " and ' become “ ” ‘ ’. Not TipTap's
// Typography extension, which also rewrites arrows, fractions and so on.
import { Extension } from "@tiptap/core";
import { Plugin, PluginKey } from "@tiptap/pm/state";

const OPENS_AFTER = /[\s([{<“‘—–-]$/u;

/** The curly quote for `quote` typed after `before`. */
export function smartQuote(before: string, quote: '"' | "'"): string {
  const open = before === "" || OPENS_AFTER.test(before);
  if (quote === '"') return open ? "“" : "”";
  return open ? "‘" : "’";
}

export interface SmartQuotesOptions {
  enabled: () => boolean;
}

export const SmartQuotes = Extension.create<SmartQuotesOptions>({
  name: "smartQuotes",
  addOptions() {
    return { enabled: () => true };
  },
  addProseMirrorPlugins() {
    const { enabled } = this.options;
    return [
      new Plugin({
        key: new PluginKey("smartQuotes"),
        props: {
          handleTextInput(view, from, to, text) {
            if ((text !== '"' && text !== "'") || !enabled()) return false;
            const $from = view.state.doc.resolve(from);
            if (!$from.parent.isTextblock) return false;
            const before = $from.parent.textBetween(
              Math.max(0, $from.parentOffset - 1),
              $from.parentOffset,
              undefined,
              " ",
            );
            view.dispatch(
              view.state.tr.insertText(smartQuote(before, text), from, to),
            );
            return true;
          },
        },
      }),
    ];
  },
});
