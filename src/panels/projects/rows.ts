// The rows the tree shows: Recent, the projects, and Trash (Phase 2 spec §4.1).
import type { NodeKind, TrashItem, TreeNode } from "../../lib/ipc";
import { findNode } from "../../library/tree";

export type RowKind = NodeKind | "recent" | "trash" | "trashed";

export interface Row {
  /** Unique per row: pseudo-folder entries get a prefix, since their documents also appear in the tree. */
  id: string;
  /** The library node, for real nodes and entries in Recent and Trash. */
  nodeId: string;
  kind: RowKind;
  name: string;
  words: number;
  /** Leaves (documents) have none, so the tree draws them without a toggle. */
  children?: Row[];
}

export const RECENT_ID = "recent:";
export const TRASH_ID = "trash:";

function toRow(n: TreeNode): Row {
  return {
    id: n.id,
    nodeId: n.id,
    kind: n.kind,
    name: n.name,
    words: n.word_count,
    children: n.kind === "document" ? undefined : n.children.map(toRow),
  };
}

export function buildRows(
  tree: TreeNode[],
  shown: TreeNode[],
  recent: string[],
  trash: TrashItem[],
  filtering: boolean,
): Row[] {
  const rows = shown.map(toRow);
  if (filtering) return rows;
  const recentDocs = recent
    .map((id) => findNode(tree, id))
    .filter((n): n is TreeNode => n?.kind === "document");
  const out: Row[] = [];
  if (recentDocs.length)
    out.push({
      id: RECENT_ID,
      nodeId: RECENT_ID,
      kind: "recent",
      name: "Recent",
      words: 0,
      children: recentDocs.map((n) => ({
        id: `${RECENT_ID}${n.id}`,
        nodeId: n.id,
        kind: "document",
        name: n.name,
        words: n.word_count,
      })),
    });
  out.push(...rows);
  out.push({
    id: TRASH_ID,
    nodeId: TRASH_ID,
    kind: "trash",
    name: "Trash",
    words: 0,
    children: trash.map((t) => ({
      id: `${TRASH_ID}${t.id}`,
      nodeId: t.id,
      kind: "trashed",
      name: t.name,
      words: 0,
    })),
  });
  return out;
}

/** Whether a row is a real node in the library tree (not Recent, Trash or their entries). */
export function isLibraryRow(id: string): boolean {
  return !id.startsWith(RECENT_ID) && !id.startsWith(TRASH_ID);
}
