// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import type { PMNode } from "../storage/prosemirror";
import {
  deleteFootnote,
  footnoteInfo,
  footnoteKey,
  insertFootnote,
  keepFootnote,
} from "./extensions/footnotes";
import { makeEditor, type TestEditor } from "./testEditor";

const ref = (fid: string): PMNode => ({ type: "footnoteRef", attrs: { fid } });
const p = (...content: (PMNode | string)[]): PMNode => ({
  type: "paragraph",
  content: content.map((c) =>
    typeof c === "string" ? { type: "text", text: c } : c,
  ),
});
const fn = (id: string, text = ""): PMNode => ({
  type: "footnote",
  attrs: { id },
  ...(text ? { content: [{ type: "text", text }] } : {}),
});
const doc = (...content: PMNode[]): PMNode => ({ type: "doc", content });
const section = (...f: PMNode[]): PMNode => ({ type: "footnotes", content: f });

let editor: TestEditor | null = null;
afterEach(() => editor?.destroy());

const ids = (e: TestEditor) => {
  const out: string[] = [];
  e.state.doc.lastChild?.forEach((f) => out.push(f.attrs.id));
  return out;
};

describe("footnote numbering", () => {
  it("numbers by first reference, then footnote refs, then unreferenced", () => {
    editor = makeEditor(
      doc(
        p("a", ref("b"), "c", ref("a"), ref("b")),
        p(ref("n")),
        section(fn("a", "A"), fn("x", "orphan"), fn("b", "B"), fn("n", "N")),
      ),
    );
    const info = footnoteInfo(editor.state.doc);
    expect(Object.fromEntries(info.numbers)).toEqual({
      b: 1,
      a: 2,
      n: 3,
      x: 4,
    });
    expect([...info.referenced].sort()).toEqual(["a", "b", "n"]);
  });

  it("counts references inside footnotes after the body's", () => {
    editor = makeEditor(
      doc(
        p(ref("a"), ref("c")),
        section(
          { type: "footnote", attrs: { id: "a" }, content: [ref("b")] },
          fn("b", "B"),
          fn("c", "C"),
        ),
      ),
    );
    const n = footnoteInfo(editor.state.doc).numbers;
    expect([n.get("a"), n.get("c"), n.get("b")]).toEqual([1, 2, 3]);
  });

  it("skips numbers that raw blocks already use as labels", () => {
    editor = makeEditor(
      doc(
        p(ref("a"), ref("b")),
        { type: "rawBlock", attrs: { text: "[^1]: kept as raw\n" } },
        section(fn("a", "A"), fn("b", "B")),
      ),
    );
    const n = footnoteInfo(editor.state.doc).numbers;
    expect([n.get("a"), n.get("b")]).toEqual([2, 3]);
  });
});

describe("footnote editing", () => {
  it("inserts a reference and an empty footnote, and moves into it", () => {
    editor = makeEditor(doc(p("one two")));
    editor.commands.setTextSelection(4);
    insertFootnote(editor);
    const json = editor.getJSON() as PMNode;
    const refNode = json.content?.[0].content?.[1];
    expect(refNode?.type).toBe("footnoteRef");
    expect(json.content?.[1].type).toBe("footnotes");
    const fid = refNode?.attrs?.fid;
    expect(json.content?.[1].content?.[0].attrs?.id).toBe(fid);
    expect(editor.state.selection.$from.parent.type.name).toBe("footnote");
    editor.commands.insertContent("Note text");
    expect(editor.state.doc.lastChild?.textContent).toBe("Note text");
  });

  it("puts a new footnote in number order", () => {
    editor = makeEditor(doc(p("ab", ref("x")), section(fn("x", "X"))));
    editor.commands.setTextSelection(2);
    insertFootnote(editor);
    const first = editor.state.doc.lastChild?.firstChild;
    expect(first?.attrs.id).not.toBe("x");
    expect(first?.textContent).toBe("");
  });

  it("reorders footnotes when references move", () => {
    editor = makeEditor(
      doc(p(ref("a")), p(ref("b")), section(fn("a", "A"), fn("b", "B"))),
    );
    // Swap the two paragraphs.
    const second = editor.state.doc.child(1);
    const first = editor.state.doc.child(0);
    editor.view.dispatch(
      editor.state.tr.replaceWith(0, first.nodeSize + second.nodeSize, [
        second,
        first,
      ]),
    );
    expect(ids(editor)).toEqual(["b", "a"]);
  });

  it("deletes an empty footnote with its last reference", () => {
    editor = makeEditor(doc(p("x", ref("a")), section(fn("a"))));
    editor.commands.setTextSelection({ from: 2, to: 3 });
    editor.commands.deleteSelection();
    expect(editor.state.doc.childCount).toBe(1);
    expect(footnoteKey.getState(editor.state)?.orphans).toEqual([]);
  });

  it("asks before deleting a footnote with text", () => {
    editor = makeEditor(doc(p("x", ref("a")), section(fn("a", "Keep?"))));
    editor.commands.setTextSelection({ from: 2, to: 3 });
    editor.commands.deleteSelection();
    expect(ids(editor)).toEqual(["a"]);
    expect(footnoteKey.getState(editor.state)?.orphans).toEqual(["a"]);
    deleteFootnote(editor, "a");
    expect(editor.state.doc.childCount).toBe(1);
    expect(footnoteKey.getState(editor.state)?.orphans).toEqual([]);
  });

  it("keeps an unreferenced footnote when asked", () => {
    editor = makeEditor(doc(p("x", ref("a")), section(fn("a", "Keep"))));
    editor.commands.setTextSelection({ from: 2, to: 3 });
    editor.commands.deleteSelection();
    keepFootnote(editor, "a");
    expect(ids(editor)).toEqual(["a"]);
    expect(footnoteKey.getState(editor.state)?.orphans).toEqual([]);
  });

  it("leaves a footnote alone when one of several references goes", () => {
    editor = makeEditor(
      doc(p("x", ref("a"), "y", ref("a")), section(fn("a", "Shared"))),
    );
    editor.commands.setTextSelection({ from: 2, to: 3 });
    editor.commands.deleteSelection();
    expect(ids(editor)).toEqual(["a"]);
    expect(footnoteKey.getState(editor.state)?.orphans).toEqual([]);
  });

  it("forgets the question when the reference comes back", () => {
    editor = makeEditor(doc(p("x", ref("a")), section(fn("a", "Back"))));
    editor.commands.setTextSelection({ from: 2, to: 3 });
    editor.commands.deleteSelection();
    editor.commands.undo();
    expect(footnoteKey.getState(editor.state)?.orphans).toEqual([]);
  });

  it("gives a pasted reference with no footnote an empty one", () => {
    editor = makeEditor(doc(p("x")));
    editor.commands.insertContentAt(2, ref("new"));
    expect(ids(editor)).toEqual(["new"]);
  });

  it("doesn't split or join footnotes with Enter or Backspace", () => {
    editor = makeEditor(
      doc(p(ref("a"), ref("b")), section(fn("a", "A"), fn("b", "B"))),
    );
    const startOfB = editor.state.doc.content.size - 3;
    editor.commands.setTextSelection(startOfB);
    expect(editor.state.selection.$from.parent.attrs.id).toBe("b");
    editor.press("Backspace");
    editor.press("Enter");
    expect(ids(editor)).toEqual(["a", "b"]);
  });

  it("numbers references on screen", () => {
    editor = makeEditor(
      doc(p(ref("b"), ref("a")), section(fn("b", "B"), fn("a", "A"))),
    );
    const sups = editor.view.dom.querySelectorAll("sup.footnote-ref");
    expect([...sups].map((s) => s.getAttribute("data-n"))).toEqual(["1", "2"]);
    const items = editor.view.dom.querySelectorAll("li.footnote");
    expect([...items].map((s) => s.getAttribute("data-n"))).toEqual(["1", "2"]);
  });
});
