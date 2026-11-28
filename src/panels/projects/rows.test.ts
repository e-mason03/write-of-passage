import { describe, expect, it } from "vitest";
import type { TreeNode } from "../../lib/ipc";
import { RECENT_ID, TRASH_ID, buildRows, isLibraryRow } from "./rows";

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
    expect(rows[2].children?.map((r) => r.name)).toEqual(["Old"]);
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
