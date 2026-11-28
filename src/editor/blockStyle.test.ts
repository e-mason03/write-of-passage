// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { applyBlockStyle, blockStyleAt, disabledStyles } from "./blockStyle";
import { makeEditor, type TestEditor } from "./testEditor";

let editor: TestEditor | null = null;
afterEach(() => editor?.destroy());

const p = (text: string) => ({
  type: "paragraph",
  content: [{ type: "text", text }],
});

describe("block styles", () => {
  it("reports and applies the style of the current block", () => {
    editor = makeEditor({ type: "doc", content: [p("Words")] });
    editor.commands.setTextSelection(2);
    expect(blockStyleAt(editor)).toBe("paragraph");
    applyBlockStyle(editor, "h2");
    expect(blockStyleAt(editor)).toBe("h2");
    applyBlockStyle(editor, "quote");
    expect(blockStyleAt(editor)).toBe("quote");
    applyBlockStyle(editor, "paragraph");
    expect(blockStyleAt(editor)).toBe("paragraph");
    applyBlockStyle(editor, "ordered");
    expect(blockStyleAt(editor)).toBe("ordered");
    applyBlockStyle(editor, "bullet");
    expect(blockStyleAt(editor)).toBe("bullet");
    applyBlockStyle(editor, "paragraph");
    expect(blockStyleAt(editor)).toBe("paragraph");
    expect(editor.state.doc.childCount).toBe(1);
  });

  it("disables headings and quotes inside lists", () => {
    editor = makeEditor({
      type: "doc",
      content: [
        {
          type: "bulletList",
          content: [{ type: "listItem", content: [p("x")] }],
        },
      ],
    });
    editor.commands.setTextSelection(3);
    expect(disabledStyles(editor)).toEqual(
      new Set(["h1", "h2", "h3", "quote"]),
    );
  });

  it("disables lists inside quotes, which can't hold them", () => {
    editor = makeEditor({
      type: "doc",
      content: [{ type: "blockquote", content: [p("quoted")] }],
    });
    editor.commands.setTextSelection(3);
    expect(disabledStyles(editor)).toEqual(new Set(["bullet", "ordered"]));
  });
});
