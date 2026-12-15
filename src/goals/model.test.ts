import { describe, expect, it } from "vitest";
import type { Goal, GoalStatus } from "../lib/ipc";
import {
  amountText,
  cardTitle,
  chartGeometry,
  countingFrom,
  fillFraction,
  localDate,
  perDayText,
  periodStart,
  periodRange,
  reachedText,
  newlyMet,
  streakText,
  wordDelta,
  fromClock,
  toClock,
  throttle,
} from "./model";

const goal: Goal = {
  id: "g",
  metric: "words",
  period: "week",
  target: 2000,
  scope: { kind: "project", project_id: "p" },
  count_mode: "net",
  target_changes: [],
  created: "2026-11-23T10:00:00Z",
  archived: null,
};

function status(patch: Partial<GoalStatus> = {}): GoalStatus {
  return {
    goal,
    period: { start: "2026-11-23", end: "2026-11-29" },
    progress: 1430,
    words: null,
    target: 2000,
    remaining: 570,
    expected_now: 1428.57,
    pace: "ahead",
    per_day_needed: 190,
    streak: 3,
    met: false,
    history: [],
    ...patch,
  };
}

const names = { p: "Essays" };

describe("goal cards", () => {
  it("names the metric, period and scope", () => {
    expect(cardTitle(goal, names)).toBe("Words · this week · Essays");
    expect(
      cardTitle(
        {
          ...goal,
          metric: "publications",
          period: "month",
          scope: { kind: "all" },
        },
        names,
      ),
    ).toBe("Publications · this month · All projects");
    expect(
      cardTitle(
        { ...goal, scope: { kind: "project", project_id: "x" } },
        names,
      ),
    ).toBe("Words · this week · A deleted project");
  });

  it("shows progress against the target", () => {
    expect(amountText(status())).toBe("1,430 / 2,000");
    expect(amountText(status({ progress: -120 }))).toBe("−120 / 2,000");
    expect(
      amountText(
        status({
          goal: { ...goal, metric: "pages" },
          progress: 6.2,
          target: 10,
          words: 1550,
        }),
      ),
    ).toBe("6.2 / 10 pages (1,550 words)");
    // Page targets can have tenths.
    expect(
      amountText(
        status({
          goal: { ...goal, metric: "pages" },
          progress: 1,
          target: 2.5,
          words: 250,
        }),
      ),
    ).toBe("1.0 / 2.5 pages (250 words)");
    expect(
      amountText(
        status({
          goal: { ...goal, metric: "publications" },
          progress: 1,
          target: 4,
        }),
      ),
    ).toBe("1 / 4");
  });

  it("fills the bar from 0 to the target, never below 0", () => {
    expect(fillFraction(status())).toBeCloseTo(0.715);
    expect(fillFraction(status({ progress: -300 }))).toBe(0);
    expect(fillFraction(status({ progress: 2500 }))).toBe(1);
  });

  it("says what's needed a day, until the goal is met", () => {
    expect(perDayText(status())).toBe("190/day to go");
    expect(perDayText(status({ per_day_needed: 189.2 }))).toBe("190/day to go");
    expect(
      perDayText(
        status({ goal: { ...goal, metric: "pages" }, per_day_needed: 0.42 }),
      ),
    ).toBe("0.5 pages/day to go");
    expect(perDayText(status({ met: true }))).toBeNull();
    expect(perDayText(status({ per_day_needed: null }))).toBeNull();
  });

  it("counts streaks in periods", () => {
    expect(streakText(3, "week")).toBe("×3 wks");
    expect(streakText(1, "week")).toBe("×1 wk");
    expect(streakText(2, "month")).toBe("×2 mos");
    expect(streakText(1, "year")).toBe("×1 yr");
    expect(streakText(0, "week")).toBeNull();
  });

  it("says where a goal starts counting", () => {
    expect(countingFrom("2026-11-23")).toBe("Counting from Monday, 23 Nov");
    expect(periodRange({ start: "2026-11-23", end: "2026-11-29" })).toBe(
      "23–29 Nov",
    );
    expect(periodRange({ start: "2026-11-30", end: "2026-12-06" })).toBe(
      "30 Nov – 6 Dec",
    );
  });
});

describe("manual word entries", () => {
  it("takes a whole number of words, away when asked", () => {
    expect(wordDelta("300", false)).toBe(300);
    expect(wordDelta(" 200 ", true)).toBe(-200);
  });

  it("refuses nothing, zero, fractions and signs", () => {
    for (const t of ["", "0", "2.5", "-20", "+20", "abc"])
      expect(wordDelta(t, false), t).toBeNull();
  });
});

describe("goal reached", () => {
  const met = (patch: Partial<GoalStatus> = {}) =>
    status({ progress: 2000, remaining: 0, met: true, ...patch });

  it("finds goals that were short and are now met", () => {
    const seen = new Set<string>();
    expect(newlyMet([status()], [met()], seen)).toEqual([met()]);
  });

  it("says nothing on the first load or for goals met before", () => {
    expect(newlyMet(null, [met()], new Set())).toEqual([]);
    expect(newlyMet([met()], [met()], new Set())).toEqual([]);
  });

  it("says nothing for a new goal, an archived one or a new period", () => {
    const archived = { ...goal, archived: "2026-11-24T00:00:00Z" };
    const nextWeek = { start: "2026-11-30", end: "2026-12-06" };
    expect(newlyMet([], [met()], new Set())).toEqual([]);
    expect(
      newlyMet(
        [status({ goal: archived })],
        [met({ goal: archived })],
        new Set(),
      ),
    ).toEqual([]);
    expect(
      newlyMet([status()], [met({ period: nextWeek })], new Set()),
    ).toEqual([]);
  });

  it("only once a period, even if the goal dips below and back", () => {
    const seen = new Set<string>();
    expect(newlyMet([status()], [met()], seen)).toHaveLength(1);
    expect(newlyMet([status()], [met()], seen)).toEqual([]);
  });

  it("names the goal and its amount", () => {
    expect(reachedText(met(), names)).toBe(
      "Words · this week · Essays: 2,000 / 2,000",
    );
  });
});

describe("reminder time", () => {
  it("splits a 24-hour time into hour, minute and AM or PM", () => {
    expect(toClock("20:00")).toEqual({ hour: 8, minute: 0, pm: true });
    expect(toClock("00:05")).toEqual({ hour: 12, minute: 5, pm: false });
    expect(toClock("12:30")).toEqual({ hour: 12, minute: 30, pm: true });
    expect(toClock("09:59")).toEqual({ hour: 9, minute: 59, pm: false });
  });

  it("joins them back into a 24-hour time", () => {
    expect(fromClock({ hour: 8, minute: 0, pm: true })).toBe("20:00");
    expect(fromClock({ hour: 12, minute: 5, pm: false })).toBe("00:05");
    expect(fromClock({ hour: 12, minute: 30, pm: true })).toBe("12:30");
    expect(fromClock({ hour: 9, minute: 7, pm: false })).toBe("09:07");
  });

  it("round-trips every minute of the day", () => {
    for (let m = 0; m < 24 * 60; m++) {
      const t = `${String(Math.floor(m / 60)).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`;
      expect(fromClock(toClock(t))).toBe(t);
    }
  });

  it("falls back to 8 PM for a time it can't read", () => {
    expect(toClock("8pm")).toEqual({ hour: 8, minute: 0, pm: true });
  });
});

describe("history chart", () => {
  const history = [
    { start: "a", end: "a", progress: 500, target: 1000 },
    { start: "b", end: "b", progress: -100, target: 1000 },
    { start: "c", end: "c", progress: 2000, target: 1500 },
  ];

  it("scales bars to the largest value or target, from one baseline", () => {
    const g = chartGeometry(history, { width: 300, height: 100 });
    expect(g.bars).toHaveLength(3);
    // The top of the scale is the larger of 2000 and 1500.
    expect(g.bars[2].height).toBeCloseTo(g.plotHeight);
    expect(g.bars[0].height).toBeCloseTo(g.plotHeight / 4);
    // Negative values draw no bar.
    expect(g.bars[1].height).toBe(0);
    for (const b of g.bars) expect(b.y + b.height).toBeCloseTo(g.baseline);
    expect(g.bars[0].targetY).toBeCloseTo(g.baseline - g.plotHeight / 2);
  });

  it("keeps bars thin and centred in their slot", () => {
    const g = chartGeometry(history, { width: 3000, height: 100 });
    for (const b of g.bars) {
      expect(b.width).toBeLessThanOrEqual(24);
      expect(b.x + b.width / 2).toBeCloseTo(b.slotX + b.slotWidth / 2);
    }
  });

  it("copes with nothing written and a zero target", () => {
    const g = chartGeometry(
      [{ start: "a", end: "a", progress: 0, target: 0 }],
      {
        width: 100,
        height: 50,
      },
    );
    expect(g.bars[0].height).toBe(0);
    expect(Number.isFinite(g.bars[0].targetY)).toBe(true);
  });
});

describe("periods", () => {
  it("starts weeks on the chosen day, and months and years on the 1st", () => {
    // 27 Nov 2026 is a Friday.
    expect(periodStart("2026-11-27", "week", "monday")).toBe("2026-11-23");
    expect(periodStart("2026-11-27", "week", "sunday")).toBe("2026-11-22");
    expect(periodStart("2026-11-27", "week", "friday")).toBe("2026-11-27");
    expect(periodStart("2026-11-27", "week", "saturday")).toBe("2026-11-21");
    expect(periodStart("2026-03-02", "week", "wednesday")).toBe("2026-02-25");
    expect(periodStart("2026-11-27", "month", "monday")).toBe("2026-11-01");
    expect(periodStart("2026-11-27", "year", "monday")).toBe("2026-01-01");
  });
});

describe("helpers", () => {
  it("formats the local date", () => {
    expect(localDate(new Date(2026, 10, 7, 23, 59))).toBe("2026-11-07");
  });

  it("throttles to one call per interval, keeping the last", () => {
    let now = 0;
    const calls: number[] = [];
    const timers: (() => void)[] = [];
    const t = throttle(() => calls.push(now), 2000, {
      now: () => now,
      later: (f) => timers.push(f),
    });
    t();
    t();
    t();
    expect(calls).toEqual([0]);
    now = 2000;
    timers.shift()?.();
    expect(calls).toEqual([0, 2000]);
    expect(timers).toHaveLength(0);
  });
});
