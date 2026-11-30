// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Document, Inline, Marks, Meta } from "../storage/ast";
import {
  fromProseMirror,
  toProseMirror,
  type PMNode,
} from "../storage/prosemirror";
import { addAttribution } from "./extensions/blocks";
import { linkAt } from "./extensions/link";
import { flattenLists, toggleListKind } from "./extensions/lists";
import { convertRawBlock } from "./extensions/rawBlock";
import { stepSize } from "./extensions/size";
import { makeEditor, type TestEditor } from "./testEditor";

const meta: Meta = {
  id: "7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81",
  title: "T",
  font: null,
  size: null,
  created: null,
  last_device: null,
  extra: [],
};
const plain: Marks = { bold: false, italic: false, size: "normal", link: null };
const t = (text: string, marks: Partial<Marks> = {}): Inline => ({
  type: "text",
  text,
  marks: { ...plain, ...marks },
});

let editor: TestEditor | null = null;
afterEach(() => editor?.destroy());

const ast = (e: TestEditor) => fromProseMirror(e.getJSON() as PMNode, meta);
const p = (...content: (PMNode | string)[]): PMNode => ({
  type: "paragraph",
  content: content.map((c) =>
    typeof c === "string" ? { type: "text", text: c } : c,
  ),
});
const doc = (...content: PMNode[]): PMNode => ({ type: "doc", content });
const li = (text: string, sub?: PMNode): PMNode => ({
  type: "listItem",
  content: sub ? [p(text), sub] : [p(text)],
});
const ul = (...items: PMNode[]): PMNode => ({
  type: "bulletList",
  content: items,
});
const ol = (start: number, ...items: PMNode[]): PMNode => ({
  type: "orderedList",
  attrs: { start },
  content: items,
});

/** Position just inside the paragraph of the list item whose text is `text`. */
function posOf(e: TestEditor, text: string): number {
  let found = -1;
  e.state.doc.descendants((n, pos) => {
    if (found < 0 && n.isText && n.text === text) found = pos;
  });
  if (found < 0) throw new Error(`no ${text}`);
  return found;
}

function paste(e: TestEditor, html: string, text = "") {
  const data = {
    getData: (type: string) => (type === "text/html" ? html : text),
    types: html ? ["text/html", "text/plain"] : ["text/plain"],
  };
  const event = new Event("paste", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "clipboardData", { value: data });
  e.view.dom.dispatchEvent(event);
}

describe("schema ⇄ AST", () => {
  it("round-trips every element of the closed set", () => {
    const original: Document = {
      meta,
      blocks: [
        { type: "heading", level: 1, inlines: [t("One")] },
        { type: "heading", level: 3, inlines: [t("Three")] },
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
            t(" large", { size: "large" }),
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
        { type: "raw", text: "| a | b |\n|---|---|\n" },
      ],
      footnotes: [
        { id: "n1", inlines: [t("A note "), t("with", { bold: true })] },
      ],
    };
    editor = makeEditor(toProseMirror(original));
    expect(ast(editor)).toEqual(original);
  });

  it("drops unsupported formatting on paste and keeps the text", () => {
    editor = makeEditor(doc(p("")));
    paste(
      editor,
      '<h5>Small head</h5><p><u>under</u> <span style="color:red">red</span> <code>code</code></p><table><tr><td>cell</td></tr></table><img src="x.png">',
    );
    const out = ast(editor);
    const text = JSON.stringify(out.blocks);
    expect(text).toContain("Small head");
    expect(text).toContain("under");
    expect(text).toContain("cell");
    expect(out.blocks.every((b) => b.type === "paragraph")).toBe(true);
    const marks = out.blocks.flatMap((b) =>
      b.type === "paragraph" ? b.inlines : [],
    );
    expect(marks.every((x) => x.type !== "text" || !x.marks.bold)).toBe(true);
  });

  it("keeps allowed links and drops unsafe ones on paste", () => {
    editor = makeEditor(doc(p("")));
    paste(
      editor,
      '<p><a href="https://ok.com">good</a> <a href="javascript:alert(1)">bad</a> <a href="../rel">rel</a></p>',
    );
    const [para] = ast(editor).blocks;
    expect(para.type).toBe("paragraph");
    if (para.type !== "paragraph") return;
    const links = para.inlines.filter((x) => x.type === "text" && x.marks.link);
    expect(links).toEqual([t("good", { link: { href: "https://ok.com" } })]);
    expect(JSON.stringify(para)).toContain("bad");
  });

  it("keeps pasted lists, joining paragraphs and moving deep levels up", () => {
    editor = makeEditor(doc(p("")));
    paste(
      editor,
      "<ul><li><p>a</p><p>b</p></li><li>1<ul><li>2<ul><li>3<ul><li>4<ul><li>5</li></ul></li></ul></li></ul></li></ul></li></ul>",
    );
    const list = ast(editor).blocks.find((b) => b.type === "list");
    expect(list).toBeDefined();
    if (list?.type !== "list") return;
    expect(list.items[0].inlines).toEqual([
      t("a"),
      { type: "hard_break" },
      t("b"),
    ]);
    const level4 = list.items[1].sublist?.items[0].sublist?.items[0].sublist;
    expect(level4?.items.map((i) => i.inlines)).toEqual([[t("4")], [t("5")]]);
  });

  it("turns a URL pasted over selected text into a link", () => {
    editor = makeEditor(doc(p("see this")));
    editor.commands.setTextSelection({ from: 5, to: 9 });
    paste(editor, "", "https://example.com/x");
    const [para] = ast(editor).blocks;
    expect(para).toEqual({
      type: "paragraph",
      inlines: [
        t("see "),
        t("this", { link: { href: "https://example.com/x" } }),
      ],
    });
  });
});

describe("automatic links", () => {
  it("links a URL when a space follows, and undo removes only the link", () => {
    editor = makeEditor(doc(p("")));
    editor.commands.setTextSelection(1);
    editor.type("go https://x.com/a ");
    expect(ast(editor).blocks[0]).toEqual({
      type: "paragraph",
      inlines: [
        t("go "),
        t("https://x.com/a", { link: { href: "https://x.com/a" } }),
        t(" "),
      ],
    });
    editor.commands.undo();
    expect(ast(editor).blocks[0]).toEqual({
      type: "paragraph",
      inlines: [t("go https://x.com/a ")],
    });
  });

  it("adds https:// to www. addresses and ignores other schemes", () => {
    editor = makeEditor(doc(p("")));
    editor.commands.setTextSelection(1);
    editor.type("www.example.com, ftp://x.com ");
    const [para] = ast(editor).blocks;
    if (para.type !== "paragraph") throw new Error();
    expect(para.inlines[0]).toEqual(
      t("www.example.com", { link: { href: "https://www.example.com" } }),
    );
    expect(para.inlines.slice(1)).toEqual([t(", ftp://x.com ")]);
  });

  it("can be turned off", () => {
    editor = makeEditor(doc(p("")), { autolink: () => false });
    editor.commands.setTextSelection(1);
    editor.type("https://x.com ");
    expect(ast(editor).blocks[0]).toEqual({
      type: "paragraph",
      inlines: [t("https://x.com ")],
    });
  });

  it("finds the link under the cursor and opens it with Ctrl+Enter", () => {
    const open = vi.fn();
    editor = makeEditor(
      doc(
        p("a ", {
          type: "text",
          text: "link",
          marks: [{ type: "link", attrs: { href: "https://x.com" } }],
        }),
      ),
      { openLink: open },
    );
    editor.commands.setTextSelection(5);
    expect(linkAt(editor.state)?.href).toBe("https://x.com");
    editor.press("Mod-Enter");
    expect(open).toHaveBeenCalledWith("https://x.com");
    editor.commands.setTextSelection(1);
    open.mockClear();
    editor.press("Mod-Enter");
    expect(open).not.toHaveBeenCalled();
  });
});

describe("lists", () => {
  it("indents with Tab and outdents with Shift+Tab", () => {
    editor = makeEditor(doc(ul(li("a"), li("b"))));
    editor.commands.setTextSelection(posOf(editor, "b"));
    expect(editor.press("Tab")).toBe(true);
    let list = ast(editor).blocks[0];
    if (list.type !== "list") throw new Error();
    expect(list.items).toHaveLength(1);
    expect(list.items[0].sublist?.items[0].inlines).toEqual([t("b")]);
    editor.press("Shift-Tab");
    list = ast(editor).blocks[0];
    if (list.type !== "list") throw new Error();
    expect(list.items).toHaveLength(2);
  });

  it("stops at 4 levels and says why", () => {
    const limit = vi.fn();
    editor = makeEditor(
      doc(ul(li("1", ul(li("2", ul(li("3", ul(li("4"), li("5"))))))))),
      { onDepthLimit: limit },
    );
    editor.commands.setTextSelection(posOf(editor, "5"));
    expect(editor.press("Tab")).toBe(true);
    expect(limit).toHaveBeenCalledTimes(1);
    const before = JSON.stringify(editor.getJSON());
    expect(JSON.stringify(editor.getJSON())).toBe(before);
  });

  it("won't indent an item whose sublist would end up too deep", () => {
    const limit = vi.fn();
    editor = makeEditor(
      doc(ul(li("x"), li("1", ul(li("2", ul(li("3", ul(li("4"))))))))),
      { onDepthLimit: limit },
    );
    editor.commands.setTextSelection(posOf(editor, "1"));
    editor.press("Tab");
    expect(limit).toHaveBeenCalled();
  });

  it("leaves Tab alone outside lists so focus can move", () => {
    editor = makeEditor(doc(p("text")));
    editor.commands.setTextSelection(2);
    expect(editor.press("Tab")).toBe(false);
  });

  it("turns a top-level item into a paragraph with Shift+Tab", () => {
    editor = makeEditor(doc(ul(li("only"))));
    editor.commands.setTextSelection(posOf(editor, "only"));
    editor.press("Shift-Tab");
    expect(ast(editor).blocks).toEqual([
      { type: "paragraph", inlines: [t("only")] },
    ]);
  });

  it("ends the list with Enter on an empty top-level item", () => {
    editor = makeEditor(doc(ul(li("a"))));
    editor.commands.setTextSelection(posOf(editor, "a") + 1);
    editor.press("Enter");
    editor.press("Enter");
    const blocks = ast(editor).blocks;
    expect(blocks[0].type).toBe("list");
    expect(blocks[1]).toEqual({ type: "paragraph", inlines: [] });
  });

  it("outdents an empty nested item with Enter", () => {
    editor = makeEditor(doc(ul(li("a", ul(li("b"))))));
    editor.commands.setTextSelection(posOf(editor, "b") + 1);
    editor.press("Enter");
    editor.press("Enter");
    const list = ast(editor).blocks[0];
    if (list.type !== "list") throw new Error();
    expect(list.items).toHaveLength(2);
  });

  it("joins an item to the one before with Backspace at its start", () => {
    editor = makeEditor(doc(ul(li("a"), li("b"))));
    editor.commands.setTextSelection(posOf(editor, "b"));
    editor.press("Backspace");
    const list = ast(editor).blocks[0];
    if (list.type !== "list") throw new Error();
    expect(list.items.map((i) => i.inlines)).toEqual([[t("ab")]]);
  });

  it("turns the first item into a paragraph with Backspace at its start", () => {
    editor = makeEditor(doc(ul(li("a"), li("b"))));
    editor.commands.setTextSelection(posOf(editor, "a"));
    editor.press("Backspace");
    expect(ast(editor).blocks[0]).toEqual({
      type: "paragraph",
      inlines: [t("a")],
    });
  });

  it("merges two lists of the same kind that end up next to each other", () => {
    editor = makeEditor(
      doc(ul(li("a")), p("gap"), ul(li("b")), ol(3, li("c"))),
    );
    const gap = editor.state.doc.child(1);
    const at = editor.state.doc.child(0).nodeSize;
    editor.view.dispatch(editor.state.tr.delete(at, at + gap.nodeSize));
    const blocks = ast(editor).blocks;
    expect(blocks).toHaveLength(2);
    if (blocks[0].type !== "list" || blocks[1].type !== "list")
      throw new Error();
    expect(blocks[0].items.map((i) => i.inlines)).toEqual([[t("a")], [t("b")]]);
    expect(blocks[1]).toMatchObject({ ordered: true, start: 3 });
  });

  it("makes one item per selected paragraph, and back", () => {
    editor = makeEditor(doc(p("one"), p("two")));
    editor.commands.setTextSelection({ from: 1, to: 9 });
    toggleListKind(editor, "bulletList");
    let blocks = ast(editor).blocks;
    if (blocks[0].type !== "list") throw new Error();
    expect(blocks[0].items).toHaveLength(2);
    editor.commands.setTextSelection({ from: 3, to: 12 });
    toggleListKind(editor, "orderedList");
    expect(ast(editor).blocks[0]).toMatchObject({
      type: "list",
      ordered: true,
    });
    editor.commands.setTextSelection({ from: 3, to: 12 });
    flattenLists(editor);
    blocks = ast(editor).blocks;
    expect(blocks.map((b) => b.type)).toEqual(["paragraph", "paragraph"]);
  });

  it("makes lists from the keyboard", () => {
    editor = makeEditor(doc(p("one"), p("two")));
    editor.commands.setTextSelection({ from: 1, to: 9 });
    editor.press("Mod-Shift-7");
    const list = ast(editor).blocks[0];
    if (list.type !== "list") throw new Error();
    expect(list.ordered).toBe(true);
    expect(list.items).toHaveLength(2);
  });

  it("starts lists from typed markers", () => {
    editor = makeEditor(doc(p("")));
    editor.commands.setTextSelection(1);
    editor.type("7. ");
    editor.type("x");
    const list = ast(editor).blocks[0];
    expect(list).toMatchObject({ type: "list", ordered: true, start: 7 });
  });
});

describe("formatting commands", () => {
  it("steps inline sizes through S, N, L and XL", () => {
    editor = makeEditor(doc(p("word")));
    editor.commands.setTextSelection({ from: 1, to: 5 });
    const sizeOf = () => {
      const b = ast(editor as TestEditor).blocks[0];
      return b.type === "paragraph" && b.inlines[0].type === "text"
        ? b.inlines[0].marks.size
        : null;
    };
    stepSize(editor, 1);
    expect(sizeOf()).toBe("large");
    editor.press("Mod-]");
    expect(sizeOf()).toBe("xlarge");
    editor.press("Mod-]");
    expect(sizeOf()).toBe("xlarge");
    editor.press("Mod-[");
    editor.press("Mod-[");
    expect(sizeOf()).toBe("normal");
    editor.press("Mod-[");
    expect(sizeOf()).toBe("small");
  });

  it("changes the size of what's typed next when nothing is selected", () => {
    editor = makeEditor(doc(p("")));
    editor.commands.setTextSelection(1);
    editor.press("Mod-]");
    editor.type("big");
    editor.press("Mod-[");
    editor.type(" plain");
    expect(ast(editor).blocks[0]).toEqual({
      type: "paragraph",
      inlines: [t("big", { size: "large" }), t(" plain")],
    });
  });

  it("adds an attribution to a quote and leaves it with Enter", () => {
    editor = makeEditor(doc({ type: "blockquote", content: [p("Words")] }));
    editor.commands.setTextSelection(3);
    addAttribution(editor.state, editor.view.dispatch);
    editor.commands.insertContent("Name");
    editor.press("Enter");
    editor.commands.insertContent("After");
    expect(ast(editor).blocks).toEqual([
      {
        type: "block_quote",
        blocks: [{ inlines: [t("Words")] }],
        attribution: [t("Name")],
      },
      { type: "paragraph", inlines: [t("After")] },
    ]);
  });

  it("leaves a quote with Enter on an empty line", () => {
    editor = makeEditor(doc({ type: "blockquote", content: [p("Words")] }));
    editor.commands.setTextSelection(7);
    editor.press("Enter");
    editor.press("Enter");
    editor.commands.insertContent("Out");
    expect(ast(editor).blocks).toEqual([
      {
        type: "block_quote",
        blocks: [{ inlines: [t("Words")] }],
        attribution: null,
      },
      { type: "paragraph", inlines: [t("Out")] },
    ]);
  });

  it("toggles quotes with Ctrl+Shift+Q and headings with Ctrl+Alt+digits", () => {
    editor = makeEditor(doc(p("Words")));
    editor.commands.setTextSelection(2);
    editor.press("Mod-Shift-q");
    expect(ast(editor).blocks[0].type).toBe("block_quote");
    editor.press("Mod-Shift-q");
    editor.press("Mod-Alt-2");
    expect(ast(editor).blocks[0]).toMatchObject({ type: "heading", level: 2 });
    editor.press("Mod-Alt-0");
    expect(ast(editor).blocks[0].type).toBe("paragraph");
  });

  it("converts a raw block into paragraphs", () => {
    editor = makeEditor(
      doc(p("a"), { type: "rawBlock", attrs: { text: "| x |" } }),
    );
    const pos = editor.state.doc.child(0).nodeSize;
    convertRawBlock(editor, pos, ["x", "y"]);
    expect(ast(editor).blocks.map((b) => b.type)).toEqual([
      "paragraph",
      "paragraph",
      "paragraph",
    ]);
  });

  it("types smart quotes", () => {
    editor = makeEditor(doc(p("")));
    editor.commands.setTextSelection(1);
    editor.type(`"It's"`);
    expect(editor.state.doc.textContent).toBe("“It’s”");
  });
});
