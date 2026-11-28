// The rows the tree shows: Recent, the projects, and Trash (Phase 2 spec §4.1).
import {
  UNSORTED_ID,
  type NodeKind,
  type TrashItem,
  type TreeNode,
  type TreeSort,
} from "../../lib/ipc";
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
  /** For an entry in Trash: what it was before it was trashed. */
  trashKind?: NodeKind;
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
      trashKind: t.kind,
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

/** Library nodes (not Unsorted) and Trash entries can be dragged. */
export function isDraggable(row: Row): boolean {
  const kind = row.kind === "trashed" ? row.trashKind : row.kind;
  return (
    (row.kind === "trashed" || isLibraryRow(row.id)) &&
    row.nodeId !== UNSORTED_ID &&
    (kind === "document" || kind === "folder" || kind === "project")
  );
}

/**
 * Whether `drag` (now under `from.parent`) can be dropped into `target`, where
 * `null` is the top level. Projects may go into folders and become folders,
 * folders may go to the top level and become projects, and Trash entries are
 * restored where they're dropped. Name and date sorts only change the view,
 * so reordering within a parent waits for Manual.
 */
export function canDrop(
  drag: Row,
  from: { parent: string | null; sort: TreeSort },
  target: Row | null,
): boolean {
  const kind = drag.kind === "trashed" ? drag.trashKind : drag.kind;
  if (!isDraggable(drag)) return false;
  if (!target)
    return kind === "folder" || (kind === "project" && drag.kind === "trashed");
  if (!isLibraryRow(target.id) || target.kind === "document") return false;
  if (target.nodeId === UNSORTED_ID && kind !== "document") return false;
  if (target.nodeId === drag.nodeId) return false;
  if (from.sort !== "manual" && from.parent === target.id) return false;
  return true;
}
