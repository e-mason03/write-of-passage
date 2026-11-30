// Pure helpers for the version history panel (Phase 3 spec §2.4).
import { diffWords } from "diff";
import type { HistoryEntry, HistoryReason } from "../../lib/ipc";

export interface DayGroup {
  /** `YYYY-MM-DD` in the display time zone. */
  key: string;
  label: string;
  entries: HistoryEntry[];
}

const dayKey = (d: Date, timeZone?: string) =>
  new Intl.DateTimeFormat("en-CA", {
    timeZone,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).format(d);

/** Entries grouped by day, keeping their order (newest first from the backend). */
export function groupByDay(
  entries: HistoryEntry[],
  timeZone?: string,
): DayGroup[] {
  const groups: DayGroup[] = [];
  for (const e of entries) {
    const d = new Date(e.taken_at);
    const key = dayKey(d, timeZone);
    let g = groups[groups.length - 1];
    if (g?.key !== key) {
      g = {
        key,
        label: d.toLocaleDateString(undefined, {
          timeZone,
          weekday: "long",
          day: "numeric",
          month: "long",
          year: "numeric",
        }),
        entries: [],
      };
      groups.push(g);
    }
    g.entries.push(e);
  }
  return groups;
}

export function changeLabel(e: HistoryEntry): string | null {
  if (e.added === null || e.removed === null) return null;
  if (!e.added && !e.removed) return "no change";
  return `+${e.added} / −${e.removed}`;
}

export const REASONS: Record<HistoryReason, { icon: string; label: string }> = {
  interval: { icon: "⏱", label: "While writing" },
  close: { icon: "⏏", label: "On close" },
  "before-restore": { icon: "↺", label: "Before a restore" },
  "before-reload": { icon: "⟳", label: "Before reloading from disk" },
  "before-overwrite": { icon: "⤓", label: "Before overwriting the disk" },
  manual: { icon: "★", label: "Saved by you" },
};

export interface DiffPart {
  text: string;
  kind: "same" | "added" | "removed";
}

/** A word-level diff from `older` to `newer`. */
export function wordDiff(older: string, newer: string): DiffPart[] {
  return diffWords(older, newer).map((p) => ({
    text: p.value,
    kind: p.added ? "added" : p.removed ? "removed" : "same",
  }));
}
