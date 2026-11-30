// The status bar's backup state, and the one-time reminder (Phase 3 §3.1).
import { useState } from "react";
import { useWorkspace, useWorkspaceApi } from "../app/workspace";
import { Modal } from "../app/Dialogs";
import { useSettings } from "../settings/context";
import { badge, shouldNag } from "./status";
import { useBackupStatus } from "./useBackupStatus";

export function BackupBadge() {
  const ws = useWorkspaceApi();
  const { status } = useBackupStatus();
  const backup = useSettings((s) => s.settings.backup);
  const update = useSettings((s) => s.update);
  const words = useWorkspace((s) =>
    s.tree.reduce((n, node) => n + node.word_count, 0),
  );
  const [dismissed, setDismissed] = useState(false);
  if (!status) return null;
  const b = badge(status, new Date());
  const openSettings = () =>
    ws.getState().set({ settings: { tab: "backups", projectId: null } });
  const nag = !dismissed && shouldNag(backup, words);
  const closeNag = () => {
    setDismissed(true);
    void update({ backup: { nagged: true } });
  };
  return (
    <>
      <button
        className={`link-button backup-badge tone-${b.tone}`}
        title={b.detail}
        onClick={openSettings}
      >
        {b.text}
      </button>
      {nag && (
        <Modal
          title="Back up your writing"
          onClose={closeNag}
          className="small"
        >
          <p>
            You've written over 1,000 words. Choose a backup folder, ideally on
            another drive, and the app keeps copies of your library on a
            schedule.
          </p>
          <div className="row">
            <button
              className="primary"
              onClick={() => {
                closeNag();
                openSettings();
              }}
            >
              Set up backups
            </button>
            <button onClick={closeNag}>Not now</button>
          </div>
        </Modal>
      )}
    </>
  );
}
