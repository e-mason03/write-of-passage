// Settings → Backups → Restore… (Phase 3 spec §5).
import { open } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { ConfirmDialog, Modal } from "../app/Dialogs";
import { useWorkspace, useWorkspaceApi } from "../app/workspace";
import {
  ipc,
  toAppError,
  type OpenedBackup,
  type RestoreMode,
  type SnapNode,
  type SnapshotListed,
} from "../lib/ipc";
import { ORIGIN_LABELS, KIND_LABELS, actionsFor, checkLabel } from "./restore";
import { formatBytes } from "./status";

export function RestoreDialog({ onClose }: { onClose: () => void }) {
  const ws = useWorkspaceApi();
  const tree = useWorkspace((s) => s.tree);
  const [files, setFiles] = useState<string[]>([]);
  const [list, setList] = useState<SnapshotListed[]>([]);
  const [chosen, setChosen] = useState<SnapshotListed | null>(null);
  const [opened, setOpened] = useState<OpenedBackup | null>(null);
  const [needsKey, setNeedsKey] = useState(false);
  const [key, setKey] = useState("");
  const [selected, setSelected] = useState<SnapNode | null>(null);
  const [mode, setMode] = useState<RestoreMode>("copy");
  const [confirmLibrary, setConfirmLibrary] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  useEffect(() => {
    ipc
      .backupList(files)
      .then(setList)
      .catch((e) => setMessage(toAppError(e).message));
  }, [files]);

  useEffect(() => () => void ipc.backupClose().catch(() => {}), []);

  const task = async (f: () => Promise<void>) => {
    setBusy(true);
    setMessage(null);
    try {
      await f();
    } catch (e) {
      const err = toAppError(e);
      if (err.code === "backup-needs-key") setNeedsKey(true);
      setMessage(err.message);
    } finally {
      setBusy(false);
    }
  };

  const openSnapshot = (s: SnapshotListed, recoveryKey: string | null = null) =>
    task(async () => {
      setChosen(s);
      setOpened(null);
      setSelected(null);
      const o = await ipc.backupOpen(s.path, recoveryKey);
      setNeedsKey(false);
      setKey("");
      setOpened(o);
    });

  const restoreItem = () =>
    selected &&
    task(async () => {
      const restore = {
        document: ipc.backupRestoreDocument,
        folder: ipc.backupRestoreFolder,
        project: ipc.backupRestoreProject,
      }[selected.kind];
      const node = await restore(selected.rel, mode);
      await ws.getState().refresh();
      if (node.kind === "document") ws.getState().open(node.id);
      setMessage(`Restored “${node.name}”.`);
    });

  const restoreLibrary = () =>
    task(async () => {
      setConfirmLibrary(false);
      await ws.getState().editorHooks?.flush();
      await ipc.backupRestoreLibrary();
      // Everything changed underneath the window: start it afresh.
      window.location.reload();
    });

  const actions = selected ? actionsFor(selected, tree) : [];

  return (
    <Modal title="Restore from a backup" onClose={onClose} className="restore">
      <div className="restore-columns">
        <section aria-label="Backups">
          <div className="row">
            <button
              onClick={() =>
                void task(async () => {
                  const p = await open({
                    multiple: false,
                    filters: [{ name: "Backups", extensions: ["zip", "age"] }],
                  });
                  if (typeof p === "string" && !files.includes(p))
                    setFiles([...files, p]);
                })
              }
            >
              Open backup file…
            </button>
          </div>
          {list.length === 0 && <p className="muted">No backups found.</p>}
          <ul className="snapshot-list">
            {list.map((s) => (
              <li key={s.path}>
                <button
                  aria-pressed={chosen?.path === s.path}
                  disabled={busy}
                  onClick={() => void openSnapshot(s)}
                >
                  <span>{new Date(s.at).toLocaleString()}</span>
                  <span className="muted">
                    {[
                      KIND_LABELS[s.kind],
                      ORIGIN_LABELS[s.origin],
                      s.encrypted ? "Encrypted" : "",
                    ]
                      .filter(Boolean)
                      .join(" · ")}
                  </span>
                  <span className="muted">
                    {s.documents !== null && `${s.documents} documents · `}
                    {s.words !== null &&
                      `${s.words.toLocaleString("en")} words · `}
                    {s.size !== null && formatBytes(s.size)}
                  </span>
                  <span
                    className={s.check === "failed" ? "field-error" : "muted"}
                  >
                    {checkLabel(s.check)}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </section>

        <section aria-label="Contents">
          {needsKey && chosen && (
            <form
              onSubmit={(e) => {
                e.preventDefault();
                void openSnapshot(chosen, key);
              }}
            >
              <label>
                Recovery key{" "}
                <input
                  type="password"
                  value={key}
                  autoComplete="off"
                  placeholder="AGE-SECRET-KEY-1…"
                  onChange={(e) => setKey(e.target.value)}
                />
              </label>
              <button className="primary" type="submit" disabled={busy}>
                Open
              </button>
            </form>
          )}
          {opened && (
            <>
              {opened.problems.length > 0 && (
                <div className="backup-problem" role="alert">
                  <strong>This backup has problems.</strong> Some files may be
                  damaged:
                  <ul>
                    {opened.problems.slice(0, 5).map((p) => (
                      <li key={p} className="mono">
                        {p}
                      </li>
                    ))}
                  </ul>
                </div>
              )}
              <p className="muted">
                {opened.summary.documents} documents,{" "}
                {opened.summary.words.toLocaleString("en")} words. Choose a
                document, folder or project, or restore the whole library.
              </p>
              <ul
                className="snap-tree"
                role="tree"
                aria-label="Backup contents"
              >
                {opened.tree.map((n) => (
                  <SnapItem
                    key={n.rel || n.id || n.name}
                    node={n}
                    selected={selected}
                    onSelect={(n) => {
                      setSelected(n);
                      setMode("copy");
                    }}
                  />
                ))}
              </ul>
              {selected && actions.length > 0 && (
                <fieldset className="restore-mode">
                  <legend>Restore “{selected.name}”</legend>
                  {actions.map((a) => (
                    <label key={a} className="check">
                      <input
                        type="radio"
                        name="restore-mode"
                        checked={mode === a}
                        onChange={() => setMode(a)}
                      />{" "}
                      {a === "copy"
                        ? "As a copy"
                        : selected.kind === "document"
                          ? "Replace the current document (its version is kept in history)"
                          : `Replace the current ${selected.kind} (it goes to the Trash)`}
                    </label>
                  ))}
                  <button
                    className="primary"
                    disabled={busy}
                    onClick={() => void restoreItem()}
                  >
                    Restore
                  </button>
                </fieldset>
              )}
              <div className="row">
                <button disabled={busy} onClick={() => setConfirmLibrary(true)}>
                  Restore the whole library…
                </button>
              </div>
            </>
          )}
          {message && <p role="status">{message}</p>}
        </section>
      </div>
      {confirmLibrary && (
        <ConfirmDialog
          title="Restore the whole library?"
          message="A full backup of the library as it is now is taken first, then everything is replaced with this backup and the window reloads."
          confirm="Restore the library"
          onConfirm={() => void restoreLibrary()}
          onCancel={() => setConfirmLibrary(false)}
        />
      )}
    </Modal>
  );
}

function SnapItem({
  node,
  selected,
  onSelect,
}: {
  node: SnapNode;
  selected: SnapNode | null;
  onSelect: (n: SnapNode) => void;
}) {
  const isSel = selected?.rel === node.rel && selected.kind === node.kind;
  return (
    <li role="treeitem" aria-selected={isSel}>
      <button
        className={`snap-node kind-${node.kind}`}
        aria-pressed={isSel}
        onClick={() => onSelect(node)}
      >
        {node.name}
      </button>
      {node.children.length > 0 && (
        <ul role="group">
          {node.children.map((c) => (
            <SnapItem
              key={c.rel}
              node={c}
              selected={selected}
              onSelect={onSelect}
            />
          ))}
        </ul>
      )}
    </li>
  );
}
