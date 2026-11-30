import { describe, expect, it } from "vitest";
import { UNSORTED_ID, type SnapNode, type TreeNode } from "../lib/ipc";
import { actionsFor, checkLabel } from "./restore";

const doc = (id: string): SnapNode => ({
  kind: "document",
  id,
  name: id,
  rel: `P/${id}.md`,
  children: [],
});
const current: TreeNode[] = [
  {
    id: "p",
    kind: "project",
    name: "P",
    word_count: 0,
    modified: 0,
    children: [
      {
        id: "a",
        kind: "document",
        name: "a",
        word_count: 0,
        modified: 0,
        children: [],
      },
    ],
  },
];

describe("restore actions", () => {
  it("offers replace only for documents still in the library", () => {
    expect(actionsFor(doc("a"), current)).toEqual(["copy", "replace"]);
    expect(actionsFor(doc("gone"), current)).toEqual(["copy"]);
  });

  it("restores projects but not Unsorted or folders as a whole", () => {
    const project: SnapNode = {
      kind: "project",
      id: "p",
      name: "P",
      rel: "P",
      children: [],
    };
    expect(actionsFor(project, current)).toEqual(["copy", "replace"]);
    expect(
      actionsFor({ ...project, id: UNSORTED_ID, rel: "" }, current),
    ).toEqual([]);
    expect(actionsFor({ ...project, kind: "folder" }, current)).toEqual([]);
  });

  it("describes a snapshot's check", () => {
    expect(checkLabel("checksum-only")).toMatch(/checksum/);
    expect(checkLabel("failed")).toMatch(/failed/i);
  });
});
