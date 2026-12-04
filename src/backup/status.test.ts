import { describe, expect, it } from "vitest";
import type { BackupStatus } from "../lib/ipc";
import { testSettings } from "../test/settings";
import { badge, formatBytes, relative, shouldNag } from "./status";

const now = new Date("2026-11-28T12:00:00Z");
const base: BackupStatus = {
  enabled: true,
  location: "/media/b",
  running: false,
  last_success: "2026-11-28T11:55:00Z",
  current_at: null,
  overdue: "none",
  unavailable_since: null,
  fallback_last: null,
  hardlinks: true,
  problems: [],
  last_verify: null,
  last_test_restore: null,
  encrypt: false,
  timer: { enabled: false, unavailable: null },
  disk_use: 1000,
  snapshots: 3,
};

describe("backup status", () => {
  it("says when backups aren't set up", () => {
    expect(badge({ ...base, location: null }, now)).toMatchObject({
      text: "Backups not set up",
      tone: "notice",
    });
  });

  it("shows the last backup when all is well", () => {
    expect(badge(base, now)).toMatchObject({
      text: "Backed up 5 min ago",
      tone: "ok",
    });
  });

  it("says the backup is up to date when a check found nothing new", () => {
    const b = badge(
      {
        ...base,
        last_success: "2026-11-26T12:00:00Z",
        current_at: "2026-11-28T11:59:00Z",
      },
      now,
    );
    expect(b).toMatchObject({ text: "Backup up to date", tone: "ok" });
    expect(b.detail).toBe("Last backup 2 days ago. Nothing has changed since.");
    // An older check than the last backup changes nothing.
    expect(
      badge({ ...base, current_at: "2026-11-28T10:00:00Z" }, now).text,
    ).toBe("Backed up 5 min ago");
  });

  it("puts problems and overdue warnings first", () => {
    const problem = {
      at: "x",
      message: "A backup failed its check twice.",
      details: [],
    };
    expect(badge({ ...base, problems: [problem] }, now)).toMatchObject({
      text: "Backup problem",
      tone: "red",
      detail: problem.message,
    });
    expect(badge({ ...base, overdue: "amber" }, now).tone).toBe("amber");
    expect(badge({ ...base, overdue: "red" }, now)).toMatchObject({
      text: "Backup overdue",
      tone: "red",
    });
  });

  it("shows a running backup and a missing drive", () => {
    expect(badge({ ...base, running: true }, now).text).toBe("Backing up…");
    expect(
      badge({ ...base, unavailable_since: "2026-11-28T10:00:00Z" }, now).text,
    ).toBe("Backup drive not found");
  });

  it("formats times and sizes", () => {
    expect(relative("2026-11-28T11:59:40Z", now)).toBe("just now");
    expect(relative("2026-11-28T09:00:00Z", now)).toBe("3 h ago");
    expect(relative("2026-11-26T12:00:00Z", now)).toBe("2 days ago");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(5 * 1024 ** 3)).toBe("5.0 GB");
  });

  it("nags once, after the first 1,000 words, until a location is set", () => {
    const b = testSettings.backup;
    expect(shouldNag(b, 999)).toBe(false);
    expect(shouldNag(b, 1000)).toBe(true);
    expect(shouldNag({ ...b, nagged: true }, 5000)).toBe(false);
    expect(shouldNag({ ...b, location: "/m" }, 5000)).toBe(false);
  });
});
