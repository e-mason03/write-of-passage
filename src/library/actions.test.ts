import { describe, expect, it, vi } from "vitest";
import { createWorkspace } from "../app/workspace";
import type { Ipc, TreeNode } from "../lib/ipc";
import { createActions } from "./actions";

const doc = (id: string, name = id): TreeNode => ({
  id,
  kind: "document",
  name,
  word_count: 0,
  modified: 0,
  children: [],
});
const tree: TreeNode[] = [
  {
    id: "p",
    kind: "project",
    name: "P",
    word_count: 0,
    modified: 0,
    children: [
      doc("a"),
      {
        id: "f",
        kind: "folder",
        name: "F",
        word_count: 0,
        modified: 0,
        children: [doc("b")],
      },
    ],
  },
];

function setup() {
  const ipc = {
    libraryTree: vi.fn(async () => tree),
    trashList: vi.fn(async () => []),
    nodeCreate: vi.fn(async () => doc("new", "Untitled")),
    nodeRename: vi.fn(async (id: string, name: string) => ({
      node: doc(id, name),
      hash: "h2",
    })),
    nodeMove: vi.fn(async () => {}),
    nodeDuplicate: vi.fn(async () => doc("copy")),
    nodeTrash: vi.fn(async () => {}),
    trashRestore: vi.fn(async () => doc("a")),
  } as unknown as Ipc;
  const ws = createWorkspace(ipc);
  ws.setState({ tree });
  const hooks = { flush: vi.fn(async () => true), renamed: vi.fn() };
  ws.getState().set({ editorHooks: hooks });
  return { ipc, ws, hooks, act: createActions(ws, ipc) };
}

describe("tree actions", () => {
  it("records each operation so it can be undone", async () => {
    const { act, ipc, ws } = setup();
    await act.move("b", "p", 0);
    expect(ipc.nodeMove).toHaveBeenCalledWith("b", "p", 0);
    expect(ws.getState().undo.size).toBe(1);
    await act.undo();
    expect(ipc.nodeMove).toHaveBeenLastCalledWith("b", "f", 0);
    expect(ws.getState().undo.size).toBe(0);
  });

  it("tells the editor when its document is renamed, and when that's undone", async () => {
    const { act, ws, hooks } = setup();
    ws.getState().open("a");
    await act.rename("a", "New");
    expect(hooks.renamed).toHaveBeenCalledWith("a", "New", "h2");
    await act.undo();
    expect(hooks.renamed).toHaveBeenLastCalledWith("a", "a", "h2");
  });

  it("saves and closes the open document before trashing what holds it", async () => {
    const { act, ws, hooks, ipc } = setup();
    ws.getState().open("b");
    await act.trash("f");
    expect(hooks.flush).toHaveBeenCalled();
    expect(ws.getState().openId).toBeNull();
    expect(ipc.nodeTrash).toHaveBeenCalledWith("f");
    await act.undo();
    expect(ipc.trashRestore).toHaveBeenCalledWith("f");
  });

  it("cancels a drop when the dragged item vanished", async () => {
    const { act, ws, ipc } = setup();
    await act.move("gone", "p", 0);
    expect(ipc.nodeMove).not.toHaveBeenCalled();
    expect(ws.getState().notice?.text).toMatch(/cancelled/);
  });

  it("shows errors as notices", async () => {
    const { act, ws, ipc } = setup();
    vi.mocked(ipc.nodeRename).mockRejectedValueOnce({
      code: "name-invalid",
      message: "Bad name",
    });
    expect(await act.rename("a", "..")).toBe(false);
    expect(ws.getState().notice?.text).toBe("Bad name");
    expect(ws.getState().undo.size).toBe(0);
  });

  it("creates documents without opening them, so naming them comes first", async () => {
    const { act, ws } = setup();
    const node = await act.create("document", "p");
    expect(node?.id).toBe("new");
    expect(ws.getState().openId).toBeNull();
    expect(ws.getState().undo.size).toBe(1);
  });
});
