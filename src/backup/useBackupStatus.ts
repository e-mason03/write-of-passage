import { useCallback, useEffect, useState } from "react";
import { onEvent } from "../lib/events";
import { ipc, type BackupStatus } from "../lib/ipc";

const POLL_MS = 30_000;

/** The backup status, refreshed after each run and every 30 seconds. */
export function useBackupStatus(): {
  status: BackupStatus | null;
  refresh: () => void;
} {
  const [status, setStatus] = useState<BackupStatus | null>(null);
  const refresh = useCallback(() => {
    ipc
      .backupStatus()
      .then(setStatus)
      .catch(() => {});
  }, []);
  useEffect(() => {
    refresh();
    const timer = setInterval(refresh, POLL_MS);
    const stop = onEvent("backup://status", refresh);
    return () => {
      clearInterval(timer);
      stop();
    };
  }, [refresh]);
  return { status, refresh };
}
