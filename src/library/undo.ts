// Undo for tree operations (Phase 2 spec §4.2): Ctrl+Z while the tree has
// focus undoes the last one, up to 20 per session.
import type { Ipc } from "../lib/ipc";

export type TreeOp =
  | { kind: "create"; id: string }
  | { kind: "duplicate"; id: string }
  | { kind: "rename"; id: string; from: string }
  | { kind: "move"; id: string; parentId: string; index: number }
  | { kind: "trash"; id: string }
  /** Restored by dragging out of Trash; undone by trashing it again. */
  | { kind: "restore"; id: string };

export const UNDO_LIMIT = 20;

export class UndoStack {
  private ops: TreeOp[] = [];

  push(op: TreeOp): void {
    this.ops.push(op);
    if (this.ops.length > UNDO_LIMIT) this.ops.shift();
  }

  pop(): TreeOp | undefined {
    return this.ops.pop();
  }

  get size(): number {
    return this.ops.length;
  }
}

/** Runs the inverse of `op`. Creating and duplicating are undone by moving to Trash. */
export async function undoOp(ipc: Ipc, op: TreeOp): Promise<void> {
  switch (op.kind) {
    case "create":
    case "duplicate":
    case "restore":
      return ipc.nodeTrash(op.id);
    case "rename":
      await ipc.nodeRename(op.id, op.from);
      return;
    case "move":
      return ipc.nodeMove(op.id, op.parentId, op.index);
    case "trash":
      await ipc.trashRestore(op.id);
      return;
  }
}
