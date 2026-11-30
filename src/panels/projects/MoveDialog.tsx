// "Move to…" from the context menu, so moving works without drag-and-drop.
import { useMemo, useState } from "react";
import { Modal } from "../../app/Dialogs";
import { UNSORTED_ID, type TreeNode } from "../../lib/ipc";
import { findNode } from "../../library/tree";

interface Target {
  id: string;
  name: string;
  depth: number;
}

function targets(tree: TreeNode[], moving: TreeNode): Target[] {
  const out: Target[] = [];
  const walk = (list: TreeNode[], depth: number) => {
    for (const n of list) {
      if (n.kind === "document" || n.id === moving.id) continue;
      if (n.id === UNSORTED_ID && moving.kind !== "document") continue;
      out.push({ id: n.id, name: n.name, depth });
      walk(n.children, depth + 1);
    }
  };
  walk(tree, 0);
  if (moving.kind === "document" && !tree.some((p) => p.id === UNSORTED_ID))
    out.push({ id: UNSORTED_ID, name: "Unsorted", depth: 0 });
  // A folder at the top level becomes a project ("" is the top level).
  if (moving.kind === "folder")
    out.push({ id: "", name: "Top level (as a project)", depth: 0 });
  return out;
}

export function MoveDialog({
  tree,
  id,
  onMove,
  onClose,
}: {
  tree: TreeNode[];
  id: string;
  onMove: (parentId: string) => void;
  onClose: () => void;
}) {
  const moving = findNode(tree, id);
  const list = useMemo(
    () => (moving ? targets(tree, moving) : []),
    [tree, moving],
  );
  const [choice, setChoice] = useState<string | null>(list[0]?.id ?? null);
  if (!moving) return null;
  return (
    <Modal title={`Move “${moving.name}”`} onClose={onClose} className="small">
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (choice !== null) onMove(choice);
        }}
      >
        {/* Radios rather than a <select>: GTK's native list blocks WebDriver. */}
        <fieldset className="move-targets">
          <legend>To</legend>
          {list.map((t) => (
            <label
              key={t.id || "top"}
              className="check"
              style={{ paddingLeft: `${t.depth * 1.2}em` }}
            >
              <input
                type="radio"
                name="move-target"
                value={t.id}
                checked={choice === t.id}
                onChange={() => setChoice(t.id)}
              />{" "}
              {t.name}
            </label>
          ))}
        </fieldset>
        <div className="row">
          <button className="primary" type="submit" disabled={choice === null}>
            Move
          </button>
          <button type="button" onClick={onClose}>
            Cancel
          </button>
        </div>
      </form>
    </Modal>
  );
}
