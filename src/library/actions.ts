// Tree operations from the Projects panel (Phase 2 spec §4.2). Each one calls
// the backend, records how to undo it, refreshes the tree, and keeps the open
// document in step.
import type { WorkspaceApi } from "../app/workspace";
import { toAppError, type Ipc, type NodeKind, type TreeNode } from "../lib/ipc";
import { findNode, parentOf, pathTo } from "./tree";
import { undoOp } from "./undo";

const DEFAULT_NAMES: Record<NodeKind, string> = {
  project: "New project",
  folder: "New folder",
  document: "Untitled",
};

export function createActions(ws: WorkspaceApi, ipc: Ipc) {
  const st = () => ws.getState();

  /**
   * Runs a backend call, showing any error. The result is wrapped because
   * commands that return nothing resolve with null, which isn't a failure.
   */
  async function run<T>(f: () => Promise<T>): Promise<{ value: T } | null> {
    try {
      return { value: await f() };
    } catch (e) {
      st().notify(toAppError(e).message);
      await st().refresh();
      return null;
    }
  }

  /** Saves and closes the open document if it's `id` or inside it. */
  async function release(id: string): Promise<void> {
    const open = st().openId;
    if (!open || !pathTo(st().tree, open).some((n) => n.id === id)) return;
    await st().editorHooks?.flush();
    st().open(null);
  }

  return {
    async create(
      kind: NodeKind,
      parentId: string | null,
    ): Promise<TreeNode | null> {
      const done = await run(() =>
        ipc.nodeCreate(parentId, kind, DEFAULT_NAMES[kind]),
      );
      if (!done) return null;
      st().undo.push({ kind: "create", id: done.value.id });
      await st().refresh();
      return done.value;
    },

    async rename(id: string, name: string): Promise<boolean> {
      const before = findNode(st().tree, id)?.name;
      const done = await run(() => ipc.nodeRename(id, name));
      if (!done) return false;
      const r = done.value;
      if (before !== undefined && before !== r.node.name)
        st().undo.push({ kind: "rename", id, from: before });
      st().editorHooks?.renamed(id, r.node.name, r.hash);
      await st().refresh();
      return true;
    },

    async move(id: string, parentId: string, index: number): Promise<boolean> {
      const tree = st().tree;
      if (!findNode(tree, id)) {
        st().notify(
          "That item was changed outside the app, so the move was cancelled.",
        );
        await st().refresh();
        return false;
      }
      // A project has no parent: undoing its move puts it back at the top level ("").
      const from = parentOf(tree, id);
      const fromIndex = from?.children.findIndex((c) => c.id === id) ?? 0;
      const ok = await run(() => ipc.nodeMove(id, parentId, index));
      if (ok === null) return false;
      st().undo.push({
        kind: "move",
        id,
        parentId: from?.id ?? "",
        index: fromIndex,
      });
      await st().refresh();
      return true;
    },

    async duplicate(id: string): Promise<TreeNode | null> {
      const done = await run(() => ipc.nodeDuplicate(id));
      if (!done) return null;
      st().undo.push({ kind: "duplicate", id: done.value.id });
      await st().refresh();
      return done.value;
    },

    async trash(id: string): Promise<boolean> {
      await release(id);
      const ok = await run(() => ipc.nodeTrash(id));
      if (ok === null) return false;
      st().undo.push({ kind: "trash", id });
      await st().refresh();
      return true;
    },

    /** Restores a Trash entry into `parentId` ("" for the top level) at `index`. */
    async restoreTo(
      id: string,
      parentId: string,
      index: number,
    ): Promise<boolean> {
      const ok = await run(async () => {
        const node = await ipc.trashRestore(id);
        // A project restored to the top level is already where it was dropped.
        if (!(parentId === "" && node.kind === "project"))
          await ipc.nodeMove(id, parentId, index);
      });
      if (ok === null) return false;
      st().undo.push({ kind: "restore", id });
      await st().refresh();
      return true;
    },

    async setCountDoc(
      containerId: string,
      docId: string | null,
    ): Promise<void> {
      await run(() => ipc.nodeSetCountDoc(containerId, docId));
      await st().refresh();
    },

    async restore(id: string): Promise<void> {
      await run(() => ipc.trashRestore(id));
      await st().refresh();
    },

    async deleteForever(id: string): Promise<void> {
      await run(() => ipc.trashDelete(id));
      await st().refresh();
    },

    async emptyTrash(): Promise<void> {
      await run(() => ipc.trashEmpty());
      await st().refresh();
    },

    async reveal(id: string): Promise<void> {
      await run(() => ipc.nodeReveal(id));
    },

    /** Undoes the last tree operation (Ctrl+Z in the tree). */
    async undo(): Promise<void> {
      const op = st().undo.pop();
      if (!op) {
        st().notify("Nothing to undo in the tree.");
        return;
      }
      if (op.kind === "create" || op.kind === "duplicate") await release(op.id);
      await run(async () => {
        if (op.kind === "rename") {
          const r = await ipc.nodeRename(op.id, op.from);
          st().editorHooks?.renamed(op.id, r.node.name, r.hash);
        } else await undoOp(ipc, op);
      });
      await st().refresh();
    },
  };
}

export type TreeActions = ReturnType<typeof createActions>;
