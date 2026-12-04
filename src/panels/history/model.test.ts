import { describe, expect, it } from "vitest";
import type { HistoryEntry } from "../../lib/ipc";
import { changeLabel, groupByDay, wordDiff } from "./model";

const entry = (taken_at: string, extra: Partial<HistoryEntry> = {}) =>
  ({
    doc_id: "d",
    taken_at,
    reason: "interval",
    name: null,
    word_count: 10,
    size_bytes: 100,
    added: null,
    removed: null,
    ...extra,
  }) satisfies HistoryEntry;

describe("history model", () => {
  it("groups entries by local day, newest first", () => {
    const groups = groupByDay(
      [
        entry("2026-11-28T15:00:00.000Z"),
        entry("2026-11-28T09:00:00.000Z"),
        entry("2026-11-27T15:00:00.000Z"),
      ],
      "UTC",
    );
    expect(groups.map((g) => g.entries.length)).toEqual([2, 1]);
    expect(groups[0].key).toBe("2026-11-28");
    expect(groups[1].key).toBe("2026-11-27");
  });

  it("uses the given time zone for the day", () => {
    const groups = groupByDay(
      [entry("2026-11-28T03:00:00.000Z"), entry("2026-11-27T20:00:00.000Z")],
      "America/Chicago",
    );
    expect(groups.map((g) => g.key)).toEqual(["2026-11-27"]);
  });

  it("labels the change since the previous entry", () => {
    expect(changeLabel(entry("x", { added: 120, removed: 35 }))).toBe(
      "+120 / −35",
    );
    expect(changeLabel(entry("x", { added: 0, removed: 0 }))).toBe("no change");
    expect(changeLabel(entry("x"))).toBeNull();
  });

  it("diffs word by word", () => {
    expect(wordDiff("the quick fox", "the slow fox")).toEqual([
      { text: "the ", kind: "same" },
      { text: "quick", kind: "removed" },
      { text: "slow", kind: "added" },
      { text: " fox", kind: "same" },
    ]);
  });
});
