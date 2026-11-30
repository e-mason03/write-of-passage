import { describe, expect, it } from "vitest";
import type { TreeNode } from "../../lib/ipc";
import { UNSORTED_ID } from "../../lib/ipc";
import {
  RECENT_ID,
  TRASH_ID,
  buildRows,
  canDrop,
  isLibraryRow,
  type Row,
} from "./rows";

const d = (id: string): TreeNode => ({
  id,
  kind: "document",
  name: id.toUpperCase(),
  word_count: 3,
  modified: 0,
  children: [],
});
const tree: TreeNode[] = [
  {
    id: "p",
    kind: "project",
    name: "P",
    word_count: 6,
    modified: 0,
    children: [d("a"), d("b")],
  },
];

describe("buildRows", () => {
  it("puts Recent first and Trash last, hiding deleted recent documents", () => {
    const rows = buildRows(
      tree,
      tree,
      ["b", "gone", "p"],
      [
        {
          id: "t",
          kind: "document",
          name: "Old",
          trashed_at: "2026-11-28T00:00:00Z",
        },
      ],
      false,
    );
    expect(rows.map((r) => r.id)).toEqual([RECENT_ID, "p", TRASH_ID]);
    expect(rows[0].children?.map((r) => [r.id, r.nodeId])).toEqual([
      [`${RECENT_ID}b`, "b"],
    ]);
    expect(rows[2].children?.map((r) => [r.name, r.trashKind])).toEqual([
      ["Old", "document"],
    ]);
    expect(rows[1].children?.[0].children).toBeUndefined();
  });

  it("shows only the filtered projects while filtering", () => {
    expect(buildRows(tree, tree, ["a"], [], true).map((r) => r.id)).toEqual([
      "p",
    ]);
  });

  it("leaves out Recent when nothing was opened", () => {
    expect(buildRows(tree, tree, [], [], false).map((r) => r.id)).toEqual([
      "p",
      TRASH_ID,
    ]);
  });

  it("tells library rows from pseudo-folder rows", () => {
    expect(isLibraryRow("p")).toBe(true);
    expect(isLibraryRow(`${RECENT_ID}a`)).toBe(false);
    expect(isLibraryRow(TRASH_ID)).toBe(false);
  });
});

describe("canDrop", () => {
  const r = (
    id: string,
    kind: Row["kind"],
    trashKind?: Row["trashKind"],
  ): Row => ({
    id,
    nodeId: id.replace(/^(trash|recent):/, ""),
    kind,
    name: id,
    words: 0,
    trashKind,
  });
  const project = r("p", "project");
  const other = r("q", "project");
  const folderRow = r("f", "folder");
  const docRow = r("d", "document");
  const unsorted = r(UNSORTED_ID, "project");
  const at = (parent: string | null) => ({ parent, sort: "manual" as const });

  it("lets projects go into folders and folders up to the top level", () => {
    expect(canDrop(project, at(null), folderRow)).toBe(true);
    expect(canDrop(project, at(null), other)).toBe(true);
    expect(canDrop(folderRow, at("p"), null)).toBe(true);
    expect(canDrop(project, at(null), null)).toBe(false);
    expect(canDrop(docRow, at("p"), null)).toBe(false);
  });

  it("keeps Unsorted for documents", () => {
    expect(canDrop(docRow, at("p"), unsorted)).toBe(true);
    expect(canDrop(folderRow, at("p"), unsorted)).toBe(false);
    expect(canDrop(project, at(null), unsorted)).toBe(false);
    expect(canDrop(unsorted, at(null), folderRow)).toBe(false);
  });

  it("restores Trash entries by dragging them into the tree", () => {
    expect(
      canDrop(r("trash:d", "trashed", "document"), at(TRASH_ID), folderRow),
    ).toBe(true);
    expect(
      canDrop(r("trash:d", "trashed", "document"), at(TRASH_ID), null),
    ).toBe(false);
    expect(canDrop(r("trash:f", "trashed", "folder"), at(TRASH_ID), null)).toBe(
      true,
    );
    expect(
      canDrop(r("trash:f", "trashed", "folder"), at(TRASH_ID), unsorted),
    ).toBe(false);
  });

  it("never drops into documents, Recent or Trash, or drags them", () => {
    expect(canDrop(docRow, at("p"), r("x", "document"))).toBe(false);
    expect(canDrop(docRow, at("p"), r(TRASH_ID, "trash"))).toBe(false);
    expect(canDrop(docRow, at("p"), r(RECENT_ID, "recent"))).toBe(false);
    expect(canDrop(r("recent:d", "document"), at(RECENT_ID), folderRow)).toBe(
      false,
    );
    expect(canDrop(r(TRASH_ID, "trash"), at(null), folderRow)).toBe(false);
  });

  it("only reorders within a parent in Manual sort", () => {
    expect(canDrop(docRow, { parent: "f", sort: "name" }, folderRow)).toBe(
      false,
    );
    expect(canDrop(docRow, { parent: "p", sort: "name" }, folderRow)).toBe(
      true,
    );
    expect(canDrop(docRow, at("f"), folderRow)).toBe(true);
  });
});
