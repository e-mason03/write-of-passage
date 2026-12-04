import { open } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { RecoverLibrary } from "../backup/RecoverLibrary";
import { ipc, toAppError, type AppError, type LibraryInfo } from "../lib/ipc";
import { useSettings } from "../settings/context";

interface Props {
  defaultPath: string | null;
  initialError: AppError | null;
  onOpened: (library: LibraryInfo) => void;
}

const MESSAGES: Partial<Record<AppError["code"], string>> = {
  "library-not-found":
    "That folder isn't a Write of Passage library. Use “Choose a folder…” to make it one.",
};

/** First-run screen, also shown when the saved library can't be opened (Phase 0 §5). */
export function LibraryPicker({ defaultPath, initialError, onOpened }: Props) {
  const [error, setError] = useState<AppError | null>(initialError);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [recovering, setRecovering] = useState(false);
  const savedPath = useSettings((s) => s.settings.library_path);
  const backupLocation = useSettings((s) => s.settings.backup.location);
  // Where a backup goes back to: the library that went missing, or the default.
  const target = savedPath ?? defaultPath;
  // The saved library is gone or emptied, not a first run.
  const lost = initialError?.code === "library-not-found" && savedPath;

  const run = async (task: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await task();
    } catch (e) {
      setError(toAppError(e));
    } finally {
      setBusy(false);
    }
  };

  // Opens a library, or offers the folder as a new one.
  const chooseFolder = (path: string) =>
    run(async () => {
      const state = await ipc.libraryInspect(path);
      if (state === "library") onOpened(await ipc.libraryOpen(path));
      else if (state === "has-files") setConfirming(path);
      else onOpened(await ipc.libraryCreate(path));
    });

  const pickFolder = async () => {
    const picked = await open({ directory: true, multiple: false });
    return typeof picked === "string" ? picked : null;
  };

  return (
    <main className="picker">
      <div className="picker-card">
        <h1>Write of Passage</h1>
        <p className="muted">
          Choose where your library lives. Every document is a plain Markdown
          file in this folder.
        </p>

        {error && (
          <p className="error" role="alert">
            {lost && error === initialError ? (
              <>
                Your library at <span className="path">{savedPath}</span> is
                missing or was emptied.
                {backupLocation
                  ? " Restore it from a backup, or choose another folder."
                  : " Choose another folder, or open an existing library."}
              </>
            ) : (
              (MESSAGES[error.code] ?? error.message)
            )}
          </p>
        )}

        {confirming ? (
          <div
            className="picker-actions"
            role="group"
            aria-label="Confirm folder"
          >
            <p>
              <span className="path">{confirming}</span> already has files in
              it. Use it as your library? Your files stay as they are.
            </p>
            <button
              className="primary"
              disabled={busy}
              onClick={() =>
                run(async () => {
                  onOpened(await ipc.libraryCreate(confirming));
                  setConfirming(null);
                })
              }
            >
              Use this folder
            </button>
            <button disabled={busy} onClick={() => setConfirming(null)}>
              Cancel
            </button>
          </div>
        ) : (
          <div className="picker-actions">
            {backupLocation && target && (
              <button
                className={lost ? "primary" : undefined}
                disabled={busy}
                onClick={() => setRecovering(true)}
              >
                Restore from a backup…
              </button>
            )}
            {defaultPath && (
              <button
                className={lost ? undefined : "primary"}
                disabled={busy}
                onClick={() => chooseFolder(defaultPath)}
              >
                Create library at <span className="path">{defaultPath}</span>
              </button>
            )}
            <button
              disabled={busy}
              onClick={async () => {
                const path = await pickFolder();
                if (path) await chooseFolder(path);
              }}
            >
              Choose a folder…
            </button>
            <button
              disabled={busy}
              onClick={async () => {
                const path = await pickFolder();
                if (path)
                  await run(async () => onOpened(await ipc.libraryOpen(path)));
              }}
            >
              Open existing library…
            </button>
          </div>
        )}
      </div>
      {recovering && target && (
        <RecoverLibrary
          target={target}
          onRestored={onOpened}
          onClose={() => setRecovering(false)}
        />
      )}
    </main>
  );
}
