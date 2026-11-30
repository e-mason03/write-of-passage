// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { countEditor, statusText } from "./status";
import { makeEditor, type TestEditor } from "./testEditor";

describe("statusText", () => {
  it("shows words, characters, pages and the save state", () => {
    expect(
      statusText(
        {
          words: 4560,
          chars: 25_001,
          selectedWords: null,
          save: { kind: "saved" },
        },
        250,
      ),
    ).toEqual({
      words: "4,560 words",
      chars: "25,001 characters",
      pages: "18.2 pages",
      save: "Saved",
    });
  });

  it("shows the selection's words and singular units", () => {
    const t = statusText(
      { words: 1, chars: 1, selectedWords: 1, save: { kind: "unsaved" } },
      250,
    );
    expect(t.words).toBe("1 of 1 word");
    expect(t.chars).toBe("1 character");
    expect(t.pages).toBe("0.0 pages");
    expect(t.save).toBe("Unsaved changes");
  });

  it("names every save state", () => {
    const err = { code: "io" as const, message: "x" };
    const text = (save: Parameters<typeof statusText>[0]["save"]) =>
      statusText({ words: 0, chars: 0, selectedWords: null, save }, 250).save;
    expect(text({ kind: "saving" })).toBe("Saving…");
    expect(text({ kind: "error", error: err })).toBe(
      "Couldn't save — retrying",
    );
    expect(text({ kind: "conflict", error: err })).toBe("Changed on disk");
  });
});

describe("countEditor", () => {
  let editor: TestEditor | null = null;
  afterEach(() => editor?.destroy());

  it("counts the document and the selection", () => {
    editor = makeEditor({
      type: "doc",
      content: [
        {
          type: "paragraph",
          content: [{ type: "text", text: "One two three" }],
        },
        { type: "paragraph", content: [{ type: "text", text: "four" }] },
      ],
    });
    expect(countEditor(editor)).toEqual({
      words: 4,
      chars: 17,
      selectedWords: null,
    });
    editor.commands.setTextSelection({ from: 1, to: 8 });
    expect(countEditor(editor).selectedWords).toBe(2);
  });
});
