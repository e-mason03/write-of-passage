// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { DocLoad, Ipc } from "../lib/ipc";
import type { DocBody, Meta } from "../storage/ast";
import { DocSession, type SessionView } from "./session";
import { makeEditor, type TestEditor } from "./testEditor";

const meta: Meta = {
  id: "d1",
  title: "Draft",
  font: "inter",
  size: 16,
  created: null,
  last_device: null,
  extra: [],
};
const body = (...texts: string[]): DocBody => ({
  blocks: texts.map((text) => ({
    type: "paragraph",
    inlines: [
      {
        type: "text",
        text,
        marks: { bold: false, italic: false, size: "normal", link: null },
      },
    ],
  })),
  footnotes: [],
});
const load = (hash: string, ...texts: string[]): DocLoad => ({
  meta,
  ast: body(...texts),
  hash,
  word_count: texts.length,
});

function fakeIpc(disk: { current: DocLoad }) {
  return {
    docLoad: vi.fn(async () => disk.current),
    docSave: vi.fn(
      async (
        _id: string,
        _meta: Meta,
        _ast: DocBody,
        _hash: string,
        _dirty: boolean,
      ) => ({
        hash: "saved",
        word_count: 1,
        written: true,
      }),
    ),
    docCreate: vi.fn(async () => ({
      id: "d2",
      kind: "document",
      name: "Draft",
      word_count: 0,
      modified: 0,
      children: [],
    })),
    unsavedWrite: vi.fn(async () => {}),
    unsavedDiscard: vi.fn(async () => {}),
    docMarkdown: vi.fn(async (_m: Meta, ast: DocBody) =>
      ast.blocks.map((b) => JSON.stringify(b)).join("\n"),
    ),
    historyTake: vi.fn(
      async (
        _id: string,
        _reason: string,
        _name?: string | null,
        _content?: { meta: Meta; ast: DocBody } | null,
      ) => null,
    ),
  };
}

let editor: TestEditor;
let views: SessionView[];
beforeEach(() => {
  vi.useFakeTimers();
  editor = makeEditor({ type: "doc", content: [{ type: "paragraph" }] });
  views = [];
});
afterEach(() => {
  editor.destroy();
  vi.useRealTimers();
});

const last = () => views[views.length - 1];

function setup(disk = { current: load("h1", "Hello") }) {
  const ipc = fakeIpc(disk);
  const s = new DocSession(editor, {
    ipc: ipc as unknown as Ipc,
    libraryId: "lib",
    onChange: (v) => views.push(v),
  });
  return { s, ipc, disk };
}

describe("DocSession", () => {
  it("loads without marking the document dirty or adding undo history", async () => {
    const { s } = setup();
    await s.open("d1");
    expect(editor.state.doc.textContent).toBe("Hello");
    expect(s.dirty).toBe(false);
    expect(editor.can().undo()).toBe(false);
    expect(last().meta.font).toBe("inter");
  });

  it("saves the AST with the base hash 2 seconds after an edit", async () => {
    const { s, ipc } = setup();
    await s.open("d1");
    editor.commands.insertContentAt(1, "Oh, ");
    s.changed();
    expect(last().save.kind).toBe("unsaved");
    await vi.advanceTimersByTimeAsync(2000);
    expect(ipc.docSave).toHaveBeenCalledWith(
      "d1",
      meta,
      body("Oh, Hello"),
      "h1",
      true,
    );
    expect(last().save.kind).toBe("saved");
    editor.commands.insertContentAt(1, "x");
    s.changed();
    await s.flush();
    expect(ipc.docSave.mock.calls[1][3]).toBe("saved");
  });

  it("mirrors the content after a failed save and clears it after a good one", async () => {
    const { s, ipc } = setup();
    await s.open("d1");
    ipc.docSave.mockRejectedValueOnce({ code: "io", message: "Disk full" });
    editor.commands.insertContentAt(1, "A");
    s.changed();
    expect(await s.flush()).toBe(false);
    expect(ipc.unsavedWrite).toHaveBeenCalledWith(
      "d1",
      expect.objectContaining({
        id: "d1",
        library_id: "lib",
        base_hash: "h1",
        ast: body("AHello"),
      }),
    );
    expect(last().save.kind).toBe("error");
    await vi.advanceTimersByTimeAsync(2000);
    expect(last().save.kind).toBe("saved");
    expect(ipc.unsavedDiscard).toHaveBeenCalledWith("d1");
  });

  it("reloads silently when the file changes on disk and nothing is unsaved", async () => {
    const { s, disk } = setup({ current: load("h1", "First", "Second line") });
    await s.open("d1");
    editor.commands.setTextSelection(12);
    disk.current = load("h2", "First", "Second line, edited");
    await s.changedOnDisk("h2");
    expect(editor.state.doc.textContent).toBe("FirstSecond line, edited");
    expect(editor.state.selection.from).toBe(12);
    expect(last().conflict).toBeNull();
  });

  it("ignores its own writes", async () => {
    const { s, ipc } = setup();
    await s.open("d1");
    await s.changedOnDisk("h1");
    expect(ipc.docLoad).toHaveBeenCalledTimes(1);
  });

  it("asks when the file changes on disk with unsaved edits", async () => {
    const { s, ipc, disk } = setup();
    await s.open("d1");
    editor.commands.insertContentAt(1, "Mine ");
    s.changed();
    disk.current = load("h2", "Theirs");
    await s.changedOnDisk("h2");
    expect(last().conflict).toMatchObject({ kind: "changed" });
    await vi.advanceTimersByTimeAsync(20_000);
    expect(ipc.docSave).not.toHaveBeenCalled();

    const diff = await s.compare();
    expect(diff.mine).toContain("Mine Hello");
    expect(diff.disk).toContain("Theirs");

    await s.keepMine();
    expect(ipc.docSave).toHaveBeenLastCalledWith(
      "d1",
      meta,
      body("Mine Hello"),
      "h2",
      true,
    );
    expect(last().conflict).toBeNull();
  });

  it("reloads the disk version when asked", async () => {
    const { s, disk } = setup();
    await s.open("d1");
    editor.commands.insertContentAt(1, "Mine ");
    s.changed();
    disk.current = load("h2", "Theirs");
    await s.changedOnDisk("h2");
    await s.reload();
    expect(editor.state.doc.textContent).toBe("Theirs");
    expect(s.dirty).toBe(false);
    expect(last().conflict).toBeNull();
  });

  it("treats a save conflict like a change on disk", async () => {
    const { s, ipc } = setup();
    await s.open("d1");
    ipc.docSave.mockRejectedValueOnce({
      code: "doc-conflict",
      message: "Changed",
      detail: load("h9", "Elsewhere"),
    });
    editor.commands.insertContentAt(1, "X");
    s.changed();
    await s.flush();
    expect(last().conflict).toMatchObject({ kind: "changed" });
  });

  it("offers to save a removed document as a new file", async () => {
    const { s, ipc } = setup();
    await s.open("d1");
    s.removed();
    expect(last().conflict).toEqual({ kind: "removed" });
    disk_after_create(ipc);
    await s.saveAsNew("p1");
    expect(ipc.docCreate).toHaveBeenCalledWith("p1", "Draft");
    expect(ipc.docSave).toHaveBeenLastCalledWith(
      "d2",
      expect.objectContaining({ id: "d2", font: "inter" }),
      body("Hello"),
      "new",
      true,
    );
    expect(s.id).toBe("d2");
    expect(last().conflict).toBeNull();
  });

  it("writes document settings to the front matter", async () => {
    const { s, ipc } = setup();
    await s.open("d1");
    s.setMeta({ font: "literata", size: 20 });
    await s.flush();
    expect(ipc.docSave.mock.calls[0][1]).toMatchObject({
      font: "literata",
      size: 20,
    });
  });

  it("restores a mirror of unsaved changes and saves it against its base", async () => {
    const { s, ipc } = setup();
    await s.restore({
      id: "d1",
      library_id: "lib",
      title: "Draft",
      meta,
      ast: body("Recovered words"),
      base_hash: "h0",
      saved_at: "2026-11-28T10:00:00Z",
    });
    expect(editor.state.doc.textContent).toBe("Recovered words");
    expect(s.dirty).toBe(true);
    await s.flush();
    expect(ipc.docSave).toHaveBeenCalledWith(
      "d1",
      meta,
      body("Recovered words"),
      "h0",
      true,
    );
    expect(ipc.unsavedDiscard).toHaveBeenCalledWith("d1");
  });

  it("restores a mirror into a new document when its own is gone", async () => {
    const { s, ipc } = setup();
    ipc.docLoad.mockRejectedValueOnce({
      code: "doc-not-found",
      message: "Gone",
    });
    disk_after_create(ipc);
    await s.restore({
      id: "d1",
      library_id: "lib",
      title: "Draft",
      meta,
      ast: body("Saved anyway"),
      base_hash: "h0",
      saved_at: "2026-11-28T10:00:00Z",
    });
    expect(ipc.docCreate).toHaveBeenCalledWith(
      "00000000-0000-0000-0000-000000000000",
      "Draft",
    );
    expect(s.id).toBe("d2");
    expect(ipc.unsavedDiscard).toHaveBeenCalledWith("d1");
    expect(ipc.docSave).toHaveBeenLastCalledWith(
      "d2",
      expect.objectContaining({ id: "d2" }),
      body("Saved anyway"),
      "new",
      true,
    );
  });

  it("takes the new title and hash after a rename", async () => {
    const { s, ipc } = setup();
    await s.open("d1");
    s.renamed("New title", "h5");
    editor.commands.insertContentAt(1, "x");
    s.changed();
    await s.flush();
    expect(ipc.docSave.mock.calls[0]?.[1].title).toBe("New title");
    expect(ipc.docSave.mock.calls[0][3]).toBe("h5");
  });

  describe("version history", () => {
    it("takes a close snapshot after saving", async () => {
      const { s, ipc } = setup();
      await s.open("d1");
      editor.commands.insertContentAt(1, "X");
      s.changed();
      await s.close();
      expect(ipc.docSave).toHaveBeenCalled();
      expect(ipc.historyTake).toHaveBeenCalledWith("d1", "close");
      expect(ipc.docSave.mock.invocationCallOrder[0]).toBeLessThan(
        ipc.historyTake.mock.invocationCallOrder[0],
      );
    });

    it("keeps the editor's version before a reload discards it", async () => {
      const { s, ipc, disk } = setup();
      await s.open("d1");
      editor.commands.insertContentAt(1, "Mine ");
      s.changed();
      disk.current = load("h2", "Theirs");
      await s.changedOnDisk("h2");
      await s.reload();
      expect(ipc.historyTake).toHaveBeenCalledWith(
        "d1",
        "before-reload",
        null,
        { meta, ast: body("Mine Hello") },
      );
    });

    it("keeps the disk version before Keep mine overwrites it", async () => {
      const { s, ipc, disk } = setup();
      await s.open("d1");
      editor.commands.insertContentAt(1, "Mine ");
      s.changed();
      disk.current = load("h2", "Theirs");
      await s.changedOnDisk("h2");
      await s.keepMine();
      expect(ipc.historyTake).toHaveBeenCalledWith("d1", "before-overwrite");
      expect(ipc.historyTake.mock.invocationCallOrder[0]).toBeLessThan(
        ipc.docSave.mock.invocationCallOrder[0],
      );
    });

    it("restores a version as an undoable edit after a before-restore snapshot", async () => {
      const { s, ipc } = setup();
      await s.open("d1");
      await s.restoreVersion(body("Older text"));
      expect(ipc.historyTake).toHaveBeenCalledWith("d1", "before-restore");
      expect(editor.state.doc.textContent).toBe("Older text");
      expect(s.dirty).toBe(true);
      editor.commands.undo();
      expect(editor.state.doc.textContent).toBe("Hello");
    });

    it("saves first, then takes a named manual snapshot", async () => {
      const { s, ipc } = setup();
      await s.open("d1");
      editor.commands.insertContentAt(1, "X");
      s.changed();
      await s.snapshot("manual", "Before the cut");
      expect(ipc.docSave).toHaveBeenCalled();
      expect(ipc.historyTake).toHaveBeenCalledWith(
        "d1",
        "manual",
        "Before the cut",
      );
    });
  });
});

function disk_after_create(ipc: ReturnType<typeof fakeIpc>) {
  ipc.docLoad.mockResolvedValueOnce({
    meta: { ...meta, id: "d2", font: "literata", size: 18 },
    ast: body(),
    hash: "new",
    word_count: 0,
  });
}
