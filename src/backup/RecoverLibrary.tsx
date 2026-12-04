// The first-run screen's "Restore from a backup…": brings back a library that
// was deleted, from any backup in the backup folder.
import { useEffect, useState } from "react";
import { Modal } from "../app/Dialogs";
import {
  ipc,
  toAppError,
  type LibraryInfo,
  type OpenedBackup,
  type SnapshotListed,
} from "../lib/ipc";
import { KIND_LABELS, ORIGIN_LABELS, checkLabel } from "./restore";
import { formatBytes } from "./status";
import "./backup.css";

export function RecoverLibrary({
  target,
  onRestored,
  onClose,
}: {
  target: string;
  onRestored: (library: LibraryInfo) => void;
  onClose: () => void;
}) {
  const [list, setList] = useState<SnapshotListed[] | null>(null);
  const [chosen, setChosen] = useState<SnapshotListed | null>(null);
  const [opened, setOpened] = useState<OpenedBackup | null>(null);
  const [needsKey, setNeedsKey] = useState(false);
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  useEffect(() => {
    ipc
      .backupList([])
      .then(setList)
      .catch((e) => setMessage(toAppError(e).message));
    return () => void ipc.backupClose().catch(() => {});
  }, []);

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
      setOpened(await ipc.backupOpen(s.path, recoveryKey));
      setNeedsKey(false);
      setKey("");
    });

  return (
    <Modal title="Restore from a backup" onClose={onClose} className="restore">
      <div className="restore-columns">
        <section aria-label="Backups">
          {list?.length === 0 && (
            <p className="muted">No backups found in the backup folder.</p>
          )}
          <ul className="snapshot-list">
            {list?.map((s) => (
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
                    {s.size !== null && formatBytes(s.size)}
                  </span>
                  <span className="muted">{checkLabel(s.check)}</span>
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
              <p>
                {opened.summary.documents} documents,{" "}
                {opened.summary.words.toLocaleString("en")} words. It will be
                restored to <span className="mono">{target}</span>.
              </p>
              <button
                className="primary"
                disabled={busy}
                onClick={() =>
                  void task(async () =>
                    onRestored(await ipc.backupRestoreInto()),
                  )
                }
              >
                Restore the library
              </button>
            </>
          )}
          {!opened && !needsKey && (
            <p className="muted">Choose a backup to restore.</p>
          )}
          {message && <p role="status">{message}</p>}
        </section>
      </div>
    </Modal>
  );
}
