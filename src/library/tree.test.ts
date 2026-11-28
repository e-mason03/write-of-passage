import { describe, expect, it, vi } from "vitest";
import type { Ipc, TreeNode } from "../lib/ipc";
import {
  defaultFolder,
  filterTree,
  folderCount,
  findNode,
  fold,
  fuzzyScore,
  parentOf,
  pathTo,
  quickOpen,
  sortTree,
} from "./tree";
import { UndoStack, undoOp } from "./undo";

const doc = (
  id: string,
  name: string,
  modified = 0,
  word_count = 0,
): TreeNode => ({
  id,
  kind: "document",
  name,
  word_count,
  modified,
  children: [],
});
const folder = (
  id: string,
  name: string,
  children: TreeNode[],
  kind: "project" | "folder" = "folder",
): TreeNode => ({
  id,
  kind,
  name,
  word_count: 0,
  modified: Math.max(0, ...children.map((c) => c.modified)),
  children,
});

const tree: TreeNode[] = [
  folder(
    "p1",
    "Essays",
    [
      doc("b", "beta", 30),
      doc("a", "Álpha", 10),
      folder("f", "Drafts", [doc("c", "Café notes", 20)]),
    ],
    "project",
  ),
  folder("u", "Unsorted", [doc("z", "loose", 5)], "project"),
];

describe("sortTree", () => {
  it("keeps the manual order", () => {
    expect(sortTree(tree, "manual")).toBe(tree);
  });

  it("sorts children by name or date without touching the input", () => {
    const byName = sortTree(tree, "name");
    expect(byName[0].children.map((c) => c.name)).toEqual([
      "Álpha",
      "beta",
      "Drafts",
    ]);
    const byDate = sortTree(tree, "modified");
    expect(byDate[0].children.map((c) => c.id)).toEqual(["b", "f", "a"]);
    expect(tree[0].children.map((c) => c.id)).toEqual(["b", "a", "f"]);
  });
});

describe("filterTree", () => {
  it("keeps matches and their ancestors, ignoring case and accents", () => {
    const out = filterTree(tree, "cafe");
    expect(out.map((n) => n.id)).toEqual(["p1"]);
    expect(out[0].children.map((n) => n.id)).toEqual(["f"]);
    expect(out[0].children[0].children.map((n) => n.id)).toEqual(["c"]);
    expect(filterTree(tree, "ALPHA")[0].children.map((n) => n.id)).toEqual([
      "a",
    ]);
    expect(filterTree(tree, "  ")).toBe(tree);
    expect(filterTree(tree, "nothing")).toEqual([]);
  });

  it("folds accents", () => {
    expect(fold("Crème Brûlée")).toBe("creme brulee");
  });
});

describe("lookups", () => {
  it("finds nodes, parents and paths", () => {
    expect(findNode(tree, "c")?.name).toBe("Café notes");
    expect(parentOf(tree, "c")?.id).toBe("f");
    expect(parentOf(tree, "p1")).toBeNull();
    expect(pathTo(tree, "c").map((n) => n.id)).toEqual(["p1", "f", "c"]);
  });
});

describe("quick open", () => {
  it("scores subsequences, preferring word starts and runs", () => {
    expect(fuzzyScore("cn", "Café notes")).not.toBeNull();
    expect(fuzzyScore("xyz", "Café notes")).toBeNull();
    expect(fuzzyScore("caf", "Café notes")!).toBeGreaterThan(
      fuzzyScore("cfe", "Café notes")!,
    );
  });

  it("lists documents with their project, best first", () => {
    const hits = quickOpen(tree, "a");
    expect(hits[0]).toMatchObject({ id: "a", project: "Essays" });
    expect(hits.map((h) => h.id)).toContain("c");
    expect(quickOpen(tree, "").length).toBe(4);
  });
});

describe("tree undo", () => {
  it("keeps the last 20 operations", () => {
    const s = new UndoStack();
    for (let i = 0; i < 25; i++) s.push({ kind: "create", id: String(i) });
    expect(s.size).toBe(20);
    expect(s.pop()).toEqual({ kind: "create", id: "24" });
  });

  it("undoes each operation with its inverse", async () => {
    const ipc = {
      nodeTrash: vi.fn(async () => {}),
      nodeRename: vi.fn(async () => ({ node: doc("a", "x"), hash: null })),
      nodeMove: vi.fn(async () => {}),
      trashRestore: vi.fn(async () => doc("a", "x")),
    } as unknown as Ipc;
    await undoOp(ipc, { kind: "create", id: "n" });
    await undoOp(ipc, { kind: "duplicate", id: "d" });
    await undoOp(ipc, { kind: "rename", id: "a", from: "Old" });
    await undoOp(ipc, { kind: "move", id: "a", parentId: "p1", index: 2 });
    await undoOp(ipc, { kind: "trash", id: "a" });
    await undoOp(ipc, { kind: "restore", id: "r" });
    expect(ipc.nodeTrash).toHaveBeenCalledWith("n");
    expect(ipc.nodeTrash).toHaveBeenCalledWith("d");
    expect(ipc.nodeRename).toHaveBeenCalledWith("a", "Old");
    expect(ipc.nodeMove).toHaveBeenCalledWith("a", "p1", 2);
    expect(ipc.trashRestore).toHaveBeenCalledWith("a");
    expect(ipc.nodeTrash).toHaveBeenCalledWith("r");
  });
});

describe("folderCount", () => {
  const big = { ...doc("big", "Big", 0, 900) };
  const small = { ...doc("small", "Small", 0, 100) };
  const mid = { ...doc("mid", "Mid", 0, 400) };
  const f = folder("f", "F", [big, folder("g", "G", [small, mid])]);

  it("sums, or takes the largest or smallest document", () => {
    expect(folderCount(f, "sum")).toEqual({
      words: 1400,
      documents: 3,
      chosen: null,
    });
    expect(folderCount(f, "largest")).toEqual({
      words: 900,
      documents: 3,
      chosen: "Big",
    });
    expect(folderCount(f, "smallest")).toEqual({
      words: 100,
      documents: 3,
      chosen: "Small",
    });
  });

  it("uses the chosen document, or the sum when none is chosen", () => {
    expect(folderCount({ ...f, count_doc: "mid" }, "chosen")).toEqual({
      words: 400,
      documents: 3,
      chosen: "Mid",
    });
    expect(folderCount(f, "chosen")).toEqual({
      words: 1400,
      documents: 3,
      chosen: null,
    });
    expect(
      folderCount({ ...f, count_doc: "gone" }, "chosen").chosen,
    ).toBeNull();
  });

  it("counts an empty folder as nothing", () => {
    expect(folderCount(folder("e", "E", []), "largest")).toEqual({
      words: 0,
      documents: 0,
      chosen: null,
    });
  });
});

describe("defaultFolder", () => {
  it("uses the selected folder, else the selected or open document's folder, else the first project", () => {
    expect(defaultFolder(tree, "f", null)).toBe("f");
    expect(defaultFolder(tree, "c", null)).toBe("f");
    expect(defaultFolder(tree, null, "b")).toBe("p1");
    expect(defaultFolder(tree, null, null)).toBe("p1");
    expect(defaultFolder([], null, null)).toBe(
      "00000000-0000-0000-0000-000000000000",
    );
  });
});
