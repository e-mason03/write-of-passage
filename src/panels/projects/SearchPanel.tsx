// Library search (Phase 2 spec §4.5): replaces the tree until it's closed.
import { useEffect, useRef, useState } from "react";
import { useWorkspaceApi } from "../../app/workspace";
import {
  MATCH_END,
  MATCH_START,
  ipc,
  toAppError,
  type SearchHit,
  type TreeNode,
} from "../../lib/ipc";
import { findNode } from "../../library/tree";

const SEARCH_DELAY_MS = 150;

/** A snippet with its matches marked, as text and <mark> parts. */
export function snippetParts(
  snippet: string,
): { text: string; match: boolean }[] {
  const parts: { text: string; match: boolean }[] = [];
  let rest = snippet;
  while (rest) {
    const start = rest.indexOf(MATCH_START);
    if (start < 0) {
      parts.push({ text: rest, match: false });
      break;
    }
    if (start > 0) parts.push({ text: rest.slice(0, start), match: false });
    const end = rest.indexOf(MATCH_END, start);
    const stop = end < 0 ? rest.length : end;
    parts.push({ text: rest.slice(start + 1, stop), match: true });
    rest = end < 0 ? "" : rest.slice(end + 1);
  }
  return parts.filter((p) => p.text);
}

/** Library search. With an empty box, the tree shows below it as usual. */
export function SearchPanel({
  tree,
  onSearching,
  onClose,
}: {
  tree: TreeNode[];
  onSearching: (searching: boolean) => void;
  onClose: () => void;
}) {
  const ws = useWorkspaceApi();
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [active, setActive] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.focus(), []);

  useEffect(() => {
    if (!query.trim()) return;
    let cancelled = false;
    const t = setTimeout(() => {
      ipc
        .search(query, 50)
        .then((h) => {
          if (cancelled) return;
          setHits(h);
          setActive(0);
          setError(null);
        })
        .catch((e) => !cancelled && setError(toAppError(e).message));
    }, SEARCH_DELAY_MS);
    return () => {
      cancelled = true;
      clearTimeout(t);
    };
  }, [query]);

  const open = (hit: SearchHit) => ws.getState().open(hit.id, query);
  const searching = query.trim() !== "";
  const shown = searching ? hits : [];
  useEffect(() => onSearching(searching), [searching, onSearching]);

  return (
    <div
      className={`search-panel${searching ? " searching" : ""}`}
      role="search"
    >
      <div className="search-head">
        <input
          ref={input}
          type="search"
          placeholder="Search all documents"
          aria-label="Search all documents"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") onClose();
            else if (e.key === "ArrowDown")
              setActive((a) => Math.min(shown.length - 1, a + 1));
            else if (e.key === "ArrowUp") setActive((a) => Math.max(0, a - 1));
            else if (e.key === "Enter" && shown[active]) open(shown[active]);
            else return;
            e.preventDefault();
          }}
        />
        <button onClick={onClose} aria-label="Close search">
          Close
        </button>
      </div>
      {error && <p className="field-error">{error}</p>}
      {query.trim() && !shown.length && !error && (
        <p className="muted placeholder">No matches.</p>
      )}
      <ul className="results" aria-label="Search results">
        {shown.map((h, i) => (
          <li key={h.id}>
            <button
              className={i === active ? "active" : ""}
              onClick={() => open(h)}
              onMouseEnter={() => setActive(i)}
            >
              <span className="title">{h.title}</span>
              <span className="muted project">
                {findNode(tree, h.project_id)?.name ?? ""}
              </span>
              <span className="snippet">
                {snippetParts(h.snippet).map((p, j) =>
                  p.match ? (
                    <mark key={j}>{p.text}</mark>
                  ) : (
                    <span key={j}>{p.text}</span>
                  ),
                )}
              </span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
