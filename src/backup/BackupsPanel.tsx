// Settings → Backups (Phase 3 spec §3, §4, §6, §8).
import { open, save } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { ConfirmDialog, Modal } from "../app/Dialogs";
import { useWorkspaceApi } from "../app/workspace";
import { ipc, toAppError, type BackupOutcome } from "../lib/ipc";
import { useSettings, useSettingsApi } from "../settings/context";
import { locationVerdict } from "./location";
import { RestoreDialog } from "./RestoreDialog";
import { formatBytes, relative } from "./status";
import { useBackupStatus } from "./useBackupStatus";
import "./backup.css";

const TIMER_REASONS = {
  "dev-profile":
    "Off in a development profile: systemd only reads units from your real ~/.config.",
  "no-systemd": "systemd isn't available on this system.",
  "no-home": "There's no home folder.",
} as const;

function outcomeText(o: BackupOutcome): string {
  switch (o.outcome) {
    case "done":
      return o.retried
        ? "Backed up (on the second try)."
        : "Backed up and checked.";
    case "nothing-to-do":
      return "Nothing changed since the last backup.";
    case "busy":
      return "A backup is already running.";
    case "unavailable":
      return o.fallback
        ? "The backup folder isn't available, so a copy was kept on this computer."
        : "The backup folder isn't available. Is the drive connected?";
    case "not-configured":
      return "Choose a backup folder first.";
    case "disabled":
      return "Backups are off.";
    case "failed":
      return "The backup failed. See the details below.";
  }
}

export function BackupsPanel() {
  const ws = useWorkspaceApi();
  const settingsApi = useSettingsApi();
  const backup = useSettings((s) => s.settings.backup);
  const update = useSettings((s) => s.update);
  const { status, refresh } = useBackupStatus();
  const [message, setMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [sameDisk, setSameDisk] = useState<string | null>(null);
  const [restoreOpen, setRestoreOpen] = useState(false);
  const [recoveryKey, setRecoveryKey] = useState<string | null>(null);
  const [passphrase, setPassphrase] = useState<"encrypt" | null>(null);

  const run = async (f: () => Promise<string | void>) => {
    setBusy(true);
    setMessage(null);
    try {
      const m = await f();
      if (m) setMessage(m);
    } catch (e) {
      setMessage(toAppError(e).message);
    } finally {
      setBusy(false);
      refresh();
    }
  };

  // What happened to a chosen folder gets its own dialog: in the panel's
  // text it was easy to miss.
  const [folderNotice, setFolderNotice] = useState<string | null>(null);
  const runFolder = (f: () => Promise<string | void>) =>
    run(async () => {
      try {
        const m = await f();
        if (m) setFolderNotice(m);
      } catch (e) {
        setFolderNotice(toAppError(e).message);
      }
    });

  const applyLocation = async (path: string) => {
    const s = await ipc.backupSetLocation(path);
    settingsApi.getState().replace(s);
    setSameDisk(null);
    return "Backups will go to this folder.";
  };

  const setLocation = (path: string) => runFolder(() => applyLocation(path));

  const chooseLocation = () =>
    runFolder(async () => {
      const picked = await open({ directory: true, multiple: false });
      if (typeof picked !== "string") return;
      const verdict = locationVerdict(await ipc.backupCheckLocation(picked));
      if (verdict.kind === "refused") return verdict.message;
      if (verdict.kind === "confirm") {
        setSameDisk(picked);
        return;
      }
      return applyLocation(picked);
    });

  const enableEncryption = () =>
    run(async () => {
      const secrets = await ipc.secretsStatus();
      if (secrets.kind === "file" && secrets.locked) {
        setPassphrase("encrypt");
        return;
      }
      const { recovery_key, settings } = await ipc.backupEncryptionEnable();
      settingsApi.getState().replace(settings);
      setRecoveryKey(recovery_key);
    });

  if (!status)
    return <p className="muted">Open a library to set up its backups.</p>;

  const timerReason = status.timer.unavailable
    ? TIMER_REASONS[status.timer.unavailable.reason]
    : null;
  const now = new Date();

  return (
    <section className="backups" aria-labelledby="backups-heading">
      <h3 id="backups-heading">Backup folder</h3>
      <p className="mono">{backup.location ?? "Not set up yet."}</p>
      <div className="row">
        <button className="primary" disabled={busy} onClick={chooseLocation}>
          {backup.location ? "Change folder…" : "Choose folder…"}
        </button>
        {backup.location && (
          <button
            disabled={busy}
            onClick={() =>
              run(async () => {
                const o = await ipc.backupNow();
                return outcomeText(o);
              })
            }
          >
            Back up now
          </button>
        )}
      </div>
      <p className="muted">
        It is recommended to use a different drive than the library's, so a disk
        failure can't take both.
      </p>
      {message && (
        <p role="status" className="notice-text">
          {message}
        </p>
      )}

      {backup.location && (
        <>
          <h3>Status</h3>
          <dl className="backup-facts">
            <dt>Last backup</dt>
            <dd>
              {status.last_success
                ? `${new Date(status.last_success).toLocaleString()} (${relative(status.last_success, now)})`
                : "None yet"}
            </dd>
            {status.unavailable_since && (
              <>
                <dt>Folder unavailable</dt>
                <dd>
                  since {new Date(status.unavailable_since).toLocaleString()}
                </dd>
              </>
            )}
            {status.fallback_last && status.unavailable_since && (
              <>
                <dt>Copy on this computer</dt>
                <dd>
                  {new Date(status.fallback_last).toLocaleString()}. These
                  protect against mistakes, not against this disk failing.
                </dd>
              </>
            )}
            <dt>Snapshots</dt>
            <dd>
              {status.snapshots}
              {status.disk_use !== null &&
                ` · ${formatBytes(status.disk_use)} on disk`}
            </dd>
            {status.last_test_restore && (
              <>
                <dt>Weekly test restore</dt>
                <dd>
                  {status.last_test_restore.ok ? "Passed" : "Failed"},{" "}
                  {new Date(status.last_test_restore.at).toLocaleDateString()}
                </dd>
              </>
            )}
          </dl>
          {status.hardlinks === false && !backup.encrypt && (
            <p className="muted">
              On this drive, every backup is a full copy and uses more space.
            </p>
          )}
          {status.problems.map((p) => (
            <div key={p.at + p.message} className="backup-problem" role="alert">
              <strong>{p.message}</strong>{" "}
              <span className="muted">{new Date(p.at).toLocaleString()}</span>
              {p.details.length > 0 && (
                <ul>
                  {p.details.slice(0, 10).map((d) => (
                    <li key={d} className="mono">
                      {d}
                    </li>
                  ))}
                </ul>
              )}
            </div>
          ))}

          <h3>Schedule</h3>
          <label className="check">
            <input
              type="checkbox"
              checked={backup.enabled}
              onChange={(e) =>
                void update({ backup: { enabled: e.target.checked } })
              }
            />{" "}
            Back up automatically
          </label>
          <label className="check">
            <input
              type="checkbox"
              checked={backup.hourly}
              disabled={!backup.enabled}
              onChange={(e) =>
                void update({ backup: { hourly: e.target.checked } })
              }
            />{" "}
            Every hour, when something changed
          </label>
          <label>
            Daily full copy at{" "}
            <input
              type="time"
              value={backup.daily_at}
              disabled={!backup.enabled}
              onChange={(e) =>
                e.target.value &&
                void update({ backup: { daily_at: e.target.value } })
              }
            />
          </label>
          <label className="check" title={timerReason ?? undefined}>
            <input
              type="checkbox"
              checked={backup.systemd_timer}
              disabled={busy || Boolean(timerReason)}
              onChange={(e) =>
                void run(async () => {
                  const s = await ipc.backupTimerSet(e.target.checked);
                  settingsApi.getState().replace(s);
                })
              }
            />{" "}
            Also back up while the app is closed (systemd timer)
          </label>
          {timerReason && <p className="muted">{timerReason}</p>}

          <h3>Encryption</h3>
          <label className="check">
            <input
              type="checkbox"
              checked={backup.encrypt}
              disabled={busy}
              onChange={(e) =>
                e.target.checked
                  ? void enableEncryption()
                  : void run(async () => {
                      settingsApi
                        .getState()
                        .replace(await ipc.backupEncryptionDisable());
                    })
              }
            />{" "}
            Encrypt backups
          </label>
          <p className="muted">
            Encrypted backups are full archives every time, so they use more
            space: 24 hourly, 7 daily, 4 weekly and 6 monthly are kept
            {status.disk_use !== null && status.snapshots > 0
              ? `, about ${formatBytes((status.disk_use / status.snapshots) * 41)} in all`
              : ""}
            .
          </p>
        </>
      )}

      <h3>Restore and export</h3>
      <div className="row">
        <button onClick={() => setRestoreOpen(true)}>Restore…</button>
        <button
          disabled={busy}
          onClick={() =>
            run(async () => {
              const day = new Date().toISOString().slice(0, 10);
              const path = await save({
                defaultPath: `Write of Passage ${day}.zip`,
                filters: [{ name: "Zip archive", extensions: ["zip"] }],
              });
              if (!path) return;
              const s = await ipc.backupExportZip(path);
              return `Exported ${s.documents} documents (${formatBytes(s.size)}).`;
            })
          }
        >
          Export library as .zip…
        </button>
      </div>

      {folderNotice && (
        <Modal
          title="Backup folder"
          onClose={() => setFolderNotice(null)}
          className="small"
          closeButton={false}
        >
          <p role="status">{folderNotice}</p>
          <div className="row">
            <button className="primary" onClick={() => setFolderNotice(null)}>
              OK
            </button>
          </div>
        </Modal>
      )}
      {sameDisk && (
        <ConfirmDialog
          title="Same disk as the library"
          message="This folder is on the same disk as your library, so a disk failure would take both. Use it anyway?"
          confirm="Use this folder"
          onConfirm={() => void setLocation(sameDisk)}
          onCancel={() => setSameDisk(null)}
        />
      )}
      {restoreOpen && (
        <RestoreDialog
          onClose={() => {
            setRestoreOpen(false);
            void ws.getState().refresh();
          }}
        />
      )}
      {recoveryKey && (
        <RecoveryKeyDialog
          recoveryKey={recoveryKey}
          onDone={() => setRecoveryKey(null)}
        />
      )}
      {passphrase && (
        <PassphraseDialog
          onCancel={() => setPassphrase(null)}
          onUnlocked={() => {
            setPassphrase(null);
            void enableEncryption();
          }}
        />
      )}
    </section>
  );
}

/** Shown once, when encryption is turned on (spec §8). */
function RecoveryKeyDialog({
  recoveryKey,
  onDone,
}: {
  recoveryKey: string;
  onDone: () => void;
}) {
  const [saved, setSaved] = useState(false);
  const [copied, setCopied] = useState(false);
  return (
    <Modal
      title="Your recovery key"
      onClose={() => saved && onDone()}
      closeButton={false}
      className="small"
    >
      <p>
        <strong>
          Without this key your encrypted backups can't be read, even by you.
        </strong>{" "}
        Keep it somewhere safe away from this computer, such as a password
        manager or on paper.
      </p>
      <pre className="recovery-key" aria-label="Recovery key">
        {recoveryKey}
      </pre>
      <div className="row">
        <button
          onClick={() =>
            void navigator.clipboard
              .writeText(recoveryKey)
              .then(() => setCopied(true))
          }
        >
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
      <label className="check">
        <input
          type="checkbox"
          checked={saved}
          onChange={(e) => setSaved(e.target.checked)}
        />{" "}
        I've saved my recovery key
      </label>
      <div className="row">
        <button className="primary" disabled={!saved} onClick={onDone}>
          Done
        </button>
      </div>
    </Modal>
  );
}

/** The secrets file's passphrase, asked once per session (spec §7). */
export function PassphraseDialog({
  onCancel,
  onUnlocked,
}: {
  onCancel: () => void;
  onUnlocked: () => void;
}) {
  const [value, setValue] = useState("");
  const [error, setError] = useState<string | null>(null);
  return (
    <Modal title="Unlock saved secrets" onClose={onCancel} className="small">
      <p>
        No system keyring answered, so secrets are kept in an encrypted file.
        Enter its passphrase (or choose one, the first time).
      </p>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          ipc
            .secretsUnlock(value)
            .then(onUnlocked)
            .catch((err) => setError(toAppError(err).message));
        }}
      >
        <input
          type="password"
          aria-label="Passphrase"
          autoComplete="current-password"
          value={value}
          onChange={(e) => setValue(e.target.value)}
        />
        {error && (
          <p className="field-error" role="alert">
            {error}
          </p>
        )}
        <div className="row">
          <button className="primary" type="submit">
            Unlock
          </button>
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
        </div>
      </form>
    </Modal>
  );
}
