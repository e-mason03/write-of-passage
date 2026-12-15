import { useCallback, useEffect, useMemo, useState } from "react";
import { useWorkspace } from "../app/workspace";
import { onEvent } from "../lib/events";
import {
  ipc,
  toAppError,
  UNSORTED_ID,
  type AppError,
  type GoalsStatus,
} from "../lib/ipc";
import { localDate, throttle } from "./model";

/** Refreshes at most this often after goal events (spec §4.4). */
const THROTTLE_MS = 2000;
const DAY_CHECK_MS = 60_000;

/** The Goals panel's status, kept current. */
export function useGoals(): {
  status: GoalsStatus | null;
  error: AppError | null;
  refresh: () => void;
} {
  const [status, setStatus] = useState<GoalsStatus | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const refresh = useCallback(() => {
    ipc
      .goalsStatus(localDate())
      .then((s) => {
        setStatus(s);
        setError(null);
      })
      .catch((e) => setError(toAppError(e)));
  }, []);
  useEffect(() => {
    let alive = true;
    const run = () => alive && refresh();
    run();
    const stop = onEvent("goals://changed", throttle(run, THROTTLE_MS));
    // Periods turn over at local midnight.
    let day = localDate();
    const timer = setInterval(() => {
      if (localDate() !== day) {
        day = localDate();
        run();
      }
    }, DAY_CHECK_MS);
    return () => {
      alive = false;
      stop();
      clearInterval(timer);
    };
  }, [refresh]);
  return { status, error, refresh };
}

export interface ProjectOption {
  id: string;
  name: string;
}

/** The library's projects, by name, for pickers and card titles. */
export function useProjects(): {
  projects: ProjectOption[];
  names: Record<string, string>;
} {
  const tree = useWorkspace((s) => s.tree);
  return useMemo(() => {
    const projects = tree
      .filter((n) => n.kind === "project")
      .map((n) => ({ id: n.id, name: n.name }));
    const names: Record<string, string> = { [UNSORTED_ID]: "Unsorted" };
    for (const p of projects) names[p.id] = p.name;
    return { projects, names };
  }, [tree]);
}
