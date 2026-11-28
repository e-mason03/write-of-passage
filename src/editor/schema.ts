// The closed editor schema (Phase 2 spec §2.1). Only these extensions are
// registered, so nothing else can be typed or pasted in.
import type { AnyExtension } from "@tiptap/core";
import Bold from "@tiptap/extension-bold";
import Italic from "@tiptap/extension-italic";
import Paragraph from "@tiptap/extension-paragraph";
import Text from "@tiptap/extension-text";
import {
  Dropcursor,
  Gapcursor,
  Placeholder,
  UndoRedo,
} from "@tiptap/extensions";
import {
  Attribution,
  Doc,
  Headings,
  LineBreak,
  Quote,
} from "./extensions/blocks";
import { CurrentBlock, SearchHighlight } from "./extensions/decorations";
import { Footnote, FootnoteRef, Footnotes } from "./extensions/footnotes";
import { LinkBehaviour, SafeLink } from "./extensions/link";
import { Lists } from "./extensions/lists";
import { Paste } from "./extensions/paste";
import { RawBlock } from "./extensions/rawBlock";
import { Size } from "./extensions/size";
import { SmartQuotes } from "./smartQuotes";

export interface SchemaOptions {
  smartQuotes: () => boolean;
  autolink: () => boolean;
  openLink: (href: string) => void;
  onDepthLimit: () => void;
  onConvertRaw: (
    pos: number,
    text: string,
    editor: import("@tiptap/core").Editor,
  ) => void;
}

export const noopOptions: SchemaOptions = {
  smartQuotes: () => true,
  autolink: () => true,
  openLink: () => {},
  onDepthLimit: () => {},
  onConvertRaw: () => {},
};

export function createExtensions(o: SchemaOptions): AnyExtension[] {
  return [
    Doc,
    Paragraph,
    Text,
    LineBreak,
    Headings,
    Quote,
    Attribution,
    Lists.configure({ onDepthLimit: o.onDepthLimit }),
    Bold,
    Italic,
    Size,
    SafeLink,
    LinkBehaviour.configure({ autolink: o.autolink, open: o.openLink }),
    FootnoteRef,
    Footnotes,
    Footnote,
    RawBlock.configure({ onConvert: o.onConvertRaw }),
    UndoRedo,
    Placeholder.configure({
      placeholder: ({ pos }) => (pos === 0 ? "Start writing…" : ""),
    }),
    Dropcursor,
    Gapcursor,
    SmartQuotes.configure({ enabled: o.smartQuotes }),
    Paste,
    CurrentBlock,
    SearchHighlight,
  ];
}
