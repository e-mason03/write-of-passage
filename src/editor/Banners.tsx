import { diffLines } from "diff";
import { useEditorState, type Editor } from "@tiptap/react";
import { useEffect, useRef } from "react";
import { Overlay } from "../app/Dialogs";
import {
  deleteFootnote,
  footnoteKey,
  keepFootnote,
} from "./extensions/footnotes";
import type { Conflict } from "./session";

export function ConflictBanner({
  conflict,
  onReload,
  onKeepMine,
  onCompare,
  onSaveAsNew,
  onClose,
}: {
  conflict: Conflict;
  onReload: () => void;
  onKeepMine: () => void;
  onCompare: () => void;
  onSaveAsNew: () => void;
  onClose: () => void;
}) {
  if (conflict.kind === "removed")
    return (
      <div className="banner" role="alert">
        <span>This document was removed on disk.</span>
        <button className="primary" onClick={onSaveAsNew}>
          Save as new file
        </button>
        <button onClick={onClose}>Close</button>
      </div>
    );
  return (
    <div className="banner" role="alert">
      <span>This document changed on disk.</span>
      <button onClick={onReload} title="Discard my changes">
        Reload
      </button>
      <button onClick={onKeepMine} title="Overwrite the version on disk">
        Keep mine
      </button>
      <button onClick={onCompare}>Compare</button>
    </div>
  );
}

/** Asks before deleting a footnote whose last reference went (spec §2.3). */
export function FootnoteBanner({ editor }: { editor: Editor }) {
  const pending = useEditorState({
    editor,
    selector: ({ editor: e }) => {
      const st = footnoteKey.getState(e.state);
      const id = st?.orphans[0];
      return id ? { id, n: st?.numbers.get(id) ?? 0 } : null;
    },
  });
  if (!pending) return null;
  return (
    <div className="banner" role="alert">
      <span>
        Footnote {pending.n} has no references left. Delete its text too?
      </span>
      <button onClick={() => deleteFootnote(editor, pending.id)}>
        Delete footnote
      </button>
      <button onClick={() => keepFootnote(editor, pending.id)}>Keep it</button>
    </div>
  );
}

/** A read-only side-by-side diff of the two canonical Markdown texts. */
export function DiffView({
  mine,
  disk,
  onReload,
  onKeepMine,
  onClose,
}: {
  mine: string;
  disk: string;
  onReload: () => void;
  onKeepMine: () => void;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => ref.current?.focus(), []);
  const left: { text: string; kind: string }[] = [];
  const right: { text: string; kind: string }[] = [];
  for (const part of diffLines(disk, mine)) {
    const lines = part.value.replace(/\n$/, "").split("\n");
    for (const text of lines) {
      if (part.added) {
        left.push({ text: "", kind: "pad" });
        right.push({ text, kind: "added" });
      } else if (part.removed) {
        left.push({ text, kind: "removed" });
        right.push({ text: "", kind: "pad" });
      } else {
        left.push({ text, kind: "same" });
        right.push({ text, kind: "same" });
      }
    }
  }
  return (
    <Overlay>
      <div
        className="backdrop"
        onKeyDown={(e) => e.key === "Escape" && onClose()}
      >
        <div
          ref={ref}
          className="dialog diff"
          role="dialog"
          aria-modal="true"
          aria-label="Compare versions"
          tabIndex={-1}
        >
          <header>
            <h2>Compare versions</h2>
            <button onClick={onClose}>Close</button>
          </header>
          <div className="diff-columns">
            {[
              { title: "On disk", rows: left },
              { title: "Mine", rows: right },
            ].map((col) => (
              <section key={col.title} aria-label={col.title}>
                <h3>{col.title}</h3>
                <pre>
                  {col.rows.map((r, i) => (
                    <div key={i} className={`diff-${r.kind}`}>
                      {r.text || " "}
                    </div>
                  ))}
                </pre>
              </section>
            ))}
          </div>
          <div className="row">
            <button onClick={onReload}>Reload (discard mine)</button>
            <button className="primary" onClick={onKeepMine}>
              Keep mine
            </button>
          </div>
        </div>
      </div>
    </Overlay>
  );
}
