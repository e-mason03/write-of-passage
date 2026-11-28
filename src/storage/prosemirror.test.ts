import { describe, expect, it } from "vitest";
import type { Document, Inline, Marks, Meta } from "./ast";
import { fromProseMirror, toProseMirror, type PMNode } from "./prosemirror";

const meta: Meta = {
  id: "7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81",
  title: "On Walking",
  font: "literata",
  size: 18,
  created: null,
  last_device: null,
  extra: [{ key: "tags", source: "tags: [a]" }],
};

const plain: Marks = { bold: false, italic: false, size: "normal", link: null };
const t = (text: string, marks: Partial<Marks> = {}): Inline => ({
  type: "text",
  text,
  marks: { ...plain, ...marks },
});

const doc: Document = {
  meta,
  blocks: [
    { type: "heading", level: 2, inlines: [t("Title")] },
    {
      type: "paragraph",
      inlines: [
        t("plain "),
        t("bold", { bold: true }),
        t(" "),
        t("both", { bold: true, italic: true }),
        t(" "),
        t("big link", { size: "xlarge", link: { href: "https://x.com" } }),
        { type: "hard_break" },
        t("small", { size: "small" }),
        { type: "footnote_ref", id: "n1" },
      ],
    },
    {
      type: "block_quote",
      blocks: [{ inlines: [t("Quoted")] }, { inlines: [t("Second")] }],
      attribution: [t("Name", { italic: true })],
    },
    {
      type: "list",
      ordered: true,
      start: 7,
      items: [
        { inlines: [t("seven")], sublist: null },
        {
          inlines: [t("eight")],
          sublist: {
            ordered: false,
            start: 1,
            items: [{ inlines: [t("nested")], sublist: null }],
          },
        },
      ],
    },
    { type: "raw", text: "| a | b |\n|---|---|" },
  ],
  footnotes: [{ id: "n1", inlines: [t("A note", { size: "large" })] }],
};

describe("AST ⇄ ProseMirror", () => {
  it("round-trips every node and mark", () => {
    expect(fromProseMirror(toProseMirror(doc), meta)).toEqual(doc);
  });

  it("uses the Phase 2 schema names", () => {
    const pm = toProseMirror(doc);
    expect(pm.content?.map((n) => n.type)).toEqual([
      "heading",
      "paragraph",
      "blockquote",
      "orderedList",
      "rawBlock",
      "footnotes",
    ]);
    const para = pm.content![1].content!;
    expect(para[5]).toEqual({
      type: "text",
      text: "big link",
      marks: [
        { type: "link", attrs: { href: "https://x.com" } },
        { type: "size", attrs: { size: "xl" } },
      ],
    });
    expect(para[6]).toEqual({ type: "hardBreak" });
    expect(para[8]).toEqual({ type: "footnoteRef", attrs: { fid: "n1" } });
    expect(pm.content![2].content!.map((n) => n.type)).toEqual([
      "paragraph",
      "paragraph",
      "attribution",
    ]);
    expect(pm.content![3].attrs).toEqual({ start: 7 });
    expect(pm.content![4].attrs).toEqual({ text: "| a | b |\n|---|---|" });
  });

  it("gives an empty document one empty paragraph", () => {
    const pm = toProseMirror({ blocks: [], footnotes: [] });
    expect(pm).toEqual({ type: "doc", content: [{ type: "paragraph" }] });
    expect(fromProseMirror(pm, meta).blocks).toEqual([
      { type: "paragraph", inlines: [] },
    ]);
  });

  it("merges adjacent text nodes with the same marks", () => {
    const pm: PMNode = {
      type: "doc",
      content: [
        {
          type: "paragraph",
          content: [
            { type: "text", text: "a", marks: [{ type: "bold" }] },
            { type: "text", text: "b", marks: [{ type: "bold" }] },
            { type: "text", text: "c" },
          ],
        },
      ],
    };
    expect(fromProseMirror(pm, meta).blocks).toEqual([
      { type: "paragraph", inlines: [t("ab", { bold: true }), t("c")] },
    ]);
  });

  it("drops nodes and marks it doesn't know", () => {
    const pm: PMNode = {
      type: "doc",
      content: [
        { type: "codeBlock", content: [{ type: "text", text: "x" }] },
        {
          type: "paragraph",
          content: [
            { type: "image", attrs: { src: "a.png" } },
            {
              type: "text",
              text: "kept",
              marks: [{ type: "strike" as "bold" }],
            },
          ],
        },
      ],
    };
    expect(fromProseMirror(pm, meta).blocks).toEqual([
      { type: "paragraph", inlines: [t("kept")] },
    ]);
  });
});
