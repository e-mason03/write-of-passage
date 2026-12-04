import { describe, expect, it, vi } from "vitest";
import type { Ipc, TrashItem, TreeNode } from "../lib/ipc";
import { createWorkspace } from "./workspace";

const node: TreeNode = {
  id: "p",
  kind: "project",
  name: "P",
  word_count: 0,
  modified: 0,
  children: [],
};
const item: TrashItem = {
  id: "d",
  kind: "document",
  name: "D",
  trashed_at: "2026-12-04T15:44:09Z",
};

describe("workspace refresh", () => {
  it("clears a Trash that can't be read, keeping the tree", async () => {
    const ipc = {
      libraryTree: vi.fn(async () => [node]),
      trashList: vi.fn(async () => {
        throw { code: "library-not-open", message: "No library is open." };
      }),
    } as unknown as Ipc;
    const ws = createWorkspace(ipc);
    ws.setState({ trash: [item] });
    await ws.getState().refresh();
    expect(ws.getState().tree).toEqual([node]);
    expect(ws.getState().trash).toEqual([]);
    expect(ws.getState().notice?.text).toBe("No library is open.");
  });

  it("updates the Trash even when the tree fails", async () => {
    const ipc = {
      libraryTree: vi.fn(async () => {
        throw { code: "internal", message: "Nope." };
      }),
      trashList: vi.fn(async () => [item]),
    } as unknown as Ipc;
    const ws = createWorkspace(ipc);
    await ws.getState().refresh();
    expect(ws.getState().trash).toEqual([item]);
  });
});

describe("notices", () => {
  it("keep a notice with an action up longer, and clear it when used", () => {
    vi.useFakeTimers();
    try {
      const ws = createWorkspace({} as Ipc);
      const run = vi.fn();
      ws.getState().notify("Pasted 6,000 words.", undefined, {
        label: "Don't count this paste",
        run,
      });
      vi.advanceTimersByTime(6000);
      expect(ws.getState().notice?.action?.label).toBe(
        "Don't count this paste",
      );
      ws.getState().notice?.action?.run();
      expect(run).toHaveBeenCalledOnce();
      expect(ws.getState().notice).toBeNull();
      ws.getState().notify("Plain");
      vi.advanceTimersByTime(5000);
      expect(ws.getState().notice).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});
