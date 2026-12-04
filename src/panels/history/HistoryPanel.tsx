// Version history (Phase 3 spec §2.4): the list, a preview or word diff, and
// restore actions. It takes the right panel's place while open.
import { EditorContent, useEditor } from "@tiptap/react";
import { useCallback, useEffect, useState } from "react";
import { useWorkspace, useWorkspaceApi } from "../../app/workspace";
import { createExtensions, noopOptions } from "../../editor/schema";
import { onEvent } from "../../lib/events";
import {
  ipc,
  toAppError,
  type HistoryEntry,
  type HistoryVersion,
} from "../../lib/ipc";
import { toProseMirror } from "../../storage/prosemirror";
import { REASONS, changeLabel, groupByDay, wordDiff } from "./model";
import "./history.css";

export function HistoryPanel() {
  const docId = useWorkspace((s) => s.openId);
  if (!docId)
    return (
      <p className="placeholder muted">Open a document to see its versions.</p>
    );
  // Keyed, so everything resets when another document opens.
  return <DocHistory key={docId} docId={docId} />;
}

function DocHistory({ docId }: { docId: string }) {
  const ws = useWorkspaceApi();
  const hooks = useWorkspace((s) => s.editorHooks);
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [loaded, setLoaded] = useState<HistoryVersion | null>(null);
  const version = loaded && loaded.entry.taken_at === selected ? loaded : null;
  const [current, setCurrent] = useState<string | null>(null);
  const [showChanges, setShowChanges] = useState(false);
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const notify = useCallback(
    (e: unknown) => ws.getState().notify(toAppError(e).message),
    [ws],
  );

  const reload = useCallback(() => {
    ipc.historyList(docId).then(setEntries).catch(notify);
  }, [docId, notify]);

  useEffect(() => {
    reload();
    // A save can add an interval snapshot.
    return onEvent(
      "library://changed",
      (e) => e.node_ids.includes(docId) && reload(),
    );
  }, [docId, reload]);

  useEffect(() => {
    if (!selected) return;
    let cancelled = false;
    ipc
      .historyVersion(docId, selected)
      .then((v) => !cancelled && setLoaded(v))
      .catch(notify);
    return () => {
      cancelled = true;
    };
  }, [docId, selected, notify]);

  useEffect(() => {
    if (!showChanges || !hooks) return;
    let cancelled = false;
    hooks
      .currentText()
      .then((t) => !cancelled && setCurrent(t))
      .catch(notify);
    return () => {
      cancelled = true;
    };
  }, [showChanges, hooks, version, notify]);

  const run = async (f: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await f();
    } catch (e) {
      notify(e);
    } finally {
      setBusy(false);
      reload();
    }
  };

  return (
    <div className="history">
      <form
        className="save-version"
        onSubmit={(e) => {
          e.preventDefault();
          if (!hooks) return;
          void run(async () => {
            await hooks.snapshot(name.trim() || undefined);
            setName("");
          });
        }}
      >
        <input
          aria-label="Version name (optional)"
          placeholder="Name (optional)"
          value={name}
          maxLength={120}
          onChange={(e) => setName(e.target.value)}
        />
        <button type="submit" disabled={busy || !hooks}>
          Save a version now
        </button>
      </form>
      <ol className="history-list" aria-label="Versions">
        {entries.length === 0 && (
          <li className="muted">
            No versions yet. They're saved as you write.
          </li>
        )}
        {groupByDay(entries).map((g) => (
          <li key={g.key}>
            <h4>{g.label}</h4>
            <ul>
              {g.entries.map((e) => {
                const r = REASONS[e.reason];
                const change = changeLabel(e);
                return (
                  <li key={e.taken_at}>
                    <button
                      className="history-entry"
                      aria-pressed={selected === e.taken_at}
                      onClick={() =>
                        setSelected(selected === e.taken_at ? null : e.taken_at)
                      }
                    >
                      <span
                        className="reason"
                        title={r.label}
                        aria-label={r.label}
                      >
                        {r.icon}
                      </span>
                      <span className="time">
                        {new Date(e.taken_at).toLocaleTimeString(undefined, {
                          hour: "2-digit",
                          minute: "2-digit",
                        })}
                      </span>
                      <span className="words">
                        {e.word_count.toLocaleString("en")} words
                      </span>
                      {change && <span className="change">{change}</span>}
                      {e.name && <span className="name">{e.name}</span>}
                    </button>
                  </li>
                );
              })}
            </ul>
          </li>
        ))}
      </ol>
      {version && (
        <section className="history-preview" aria-label="Selected version">
          <div className="row">
            <label className="check">
              <input
                type="checkbox"
                checked={showChanges}
                onChange={(e) => setShowChanges(e.target.checked)}
              />{" "}
              Show changes
            </label>
          </div>
          {showChanges ? (
            <WordDiff older={version.text} newer={current ?? ""} />
          ) : (
            <Preview version={version} />
          )}
          <div className="actions">
            <button
              className="primary"
              disabled={busy || !hooks}
              onClick={() =>
                hooks &&
                void run(async () => {
                  if (await hooks.restoreVersion(version.ast))
                    ws.getState().notify(
                      "Version restored. Undo puts it back.",
                    );
                })
              }
            >
              Restore this version
            </button>
            <button
              onClick={() =>
                void navigator.clipboard
                  .writeText(version.text)
                  .then(() => ws.getState().notify("Copied."))
                  .catch(notify)
              }
            >
              Copy text
            </button>
            <button
              disabled={busy}
              onClick={() =>
                void run(async () => {
                  const node = await ipc.historyRestoreAsNew(
                    docId,
                    version.entry.taken_at,
                  );
                  await ws.getState().refresh();
                  ws.getState().open(node.id);
                })
              }
            >
              Restore as new document
            </button>
          </div>
        </section>
      )}
    </div>
  );
}

function Preview({ version }: { version: HistoryVersion }) {
  const editor = useEditor(
    {
      extensions: createExtensions(noopOptions),
      editable: false,
      content: toProseMirror(version.ast),
      editorProps: {
        attributes: { class: "doc", "aria-label": "Version preview" },
      },
    },
    [version],
  );
  return (
    <div className="history-doc">
      <EditorContent editor={editor} />
    </div>
  );
}

function WordDiff({ older, newer }: { older: string; newer: string }) {
  return (
    <div className="history-diff" aria-label="Changes from this version to now">
      {wordDiff(older, newer).map((p, i) =>
        p.kind === "same" ? (
          <span key={i}>{p.text}</span>
        ) : p.kind === "added" ? (
          <ins key={i}>{p.text}</ins>
        ) : (
          <del key={i}>{p.text}</del>
        ),
      )}
    </div>
  );
}
