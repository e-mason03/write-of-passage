// Quick open (Ctrl+P): a fuzzy title match over the library (Phase 2 spec §4.5).
import { useMemo, useState } from "react";
import { quickOpen } from "../library/tree";
import { Overlay } from "./Dialogs";
import { useWorkspace, useWorkspaceApi } from "./workspace";

export function QuickOpen() {
  const ws = useWorkspaceApi();
  const tree = useWorkspace((s) => s.tree);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const hits = useMemo(() => quickOpen(tree, query, 30), [tree, query]);
  const close = () => ws.getState().set({ quickOpen: false });
  const pick = (id: string) => {
    close();
    ws.getState().open(id);
  };
  return (
    <Overlay>
      <div
        className="backdrop top"
        onMouseDown={(e) => e.target === e.currentTarget && close()}
      >
        <div
          className="palette"
          role="dialog"
          aria-modal="true"
          aria-label="Open a document"
        >
          <input
            autoFocus
            placeholder="Open a document by title"
            aria-label="Document title"
            aria-controls="quick-open-list"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setActive(0);
            }}
            onKeyDown={(e) => {
              if (e.key === "Escape") close();
              else if (e.key === "ArrowDown")
                setActive((a) => Math.min(hits.length - 1, a + 1));
              else if (e.key === "ArrowUp")
                setActive((a) => Math.max(0, a - 1));
              else if (e.key === "Enter" && hits[active]) pick(hits[active].id);
              else return;
              e.preventDefault();
            }}
          />
          <ul id="quick-open-list" role="listbox" aria-label="Documents">
            {hits.map((h, i) => (
              <li
                key={h.id}
                role="option"
                aria-selected={i === active}
                className={i === active ? "active" : ""}
                onMouseEnter={() => setActive(i)}
                onMouseDown={(e) => {
                  e.preventDefault();
                  pick(h.id);
                }}
              >
                <span>{h.title}</span>
                <span className="muted">{h.project}</span>
              </li>
            ))}
            {!hits.length && <li className="muted">No documents match.</li>}
          </ul>
        </div>
      </div>
    </Overlay>
  );
}
