// What the status bar says about backups (Phase 3 spec §3.1, §3.3, §4).
import type { BackupSettings, BackupStatus } from "../lib/ipc";

export interface Badge {
  text: string;
  tone: "notice" | "muted" | "ok" | "busy" | "amber" | "red";
  detail?: string;
}

/** The gentle reminder comes after this many words with no backup location. */
export const NAG_WORDS = 1000;

export function relative(iso: string, now: Date): string {
  const s = Math.max(0, (now.getTime() - new Date(iso).getTime()) / 1000);
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 2 * 86400) return `${Math.floor(s / 3600)} h ago`;
  return `${Math.floor(s / 86400)} days ago`;
}

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(1)} ${units[i]}`;
}

export function badge(s: BackupStatus, now: Date): Badge {
  if (!s.location)
    return {
      text: "Backups not set up",
      tone: "notice",
      detail: "Choose a backup folder in Settings → Backups.",
    };
  if (!s.enabled) return { text: "Backups off", tone: "muted" };
  if (s.running) return { text: "Backing up…", tone: "busy" };
  if (s.problems.length)
    return {
      text: "Backup problem",
      tone: "red",
      detail: s.problems[0].message,
    };
  const last = s.last_success
    ? `Last backup ${relative(s.last_success, now)}.`
    : "No backup has finished yet.";
  if (s.overdue !== "none")
    return { text: "Backup overdue", tone: s.overdue, detail: last };
  if (s.unavailable_since)
    return {
      text: "Backup drive not found",
      tone: "muted",
      detail: `${last} Connect the drive and backups resume.`,
    };
  if (!s.last_success) return { text: "No backup yet", tone: "muted" };
  // A later run found the newest backup still matching the library.
  if (s.current_at && s.current_at > s.last_success)
    return {
      text: "Backup up to date",
      tone: "ok",
      detail: `${last} Nothing has changed since.`,
    };
  return { text: `Backed up ${relative(s.last_success, now)}`, tone: "ok" };
}

export function shouldNag(b: BackupSettings, words: number): boolean {
  return !b.location && !b.nagged && words >= NAG_WORDS;
}
