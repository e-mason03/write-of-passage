// What the Goals panel says and draws (Phase 4 §5), kept apart from React.
import type {
  DateRange,
  Goal,
  GoalMetric,
  GoalPeriod,
  GoalPoint,
  GoalStatus,
  Pace,
  Weekday,
} from "../lib/ipc";

const fmt = new Intl.NumberFormat("en", { maximumFractionDigits: 0 });
/** Page targets: tenths only when there are some ("10", "2.5"). */
const fmtTarget = new Intl.NumberFormat("en", { maximumFractionDigits: 1 });
const fmt1 = new Intl.NumberFormat("en", {
  minimumFractionDigits: 1,
  maximumFractionDigits: 1,
});

/** Thousands separators and a real minus sign. */
export function formatCount(n: number): string {
  const s = fmt.format(Math.abs(n));
  return n < 0 && Math.round(n) !== 0 ? `−${s}` : s;
}

function formatPages(n: number): string {
  const s = fmt1.format(Math.abs(n));
  return n < 0 ? `−${s}` : s;
}

/** The local calendar date, YYYY-MM-DD: goals use local dates (spec §2.3). */
export function localDate(d: Date = new Date()): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

export const METRIC_LABEL: Record<GoalMetric, string> = {
  words: "Words",
  pages: "Pages",
  publications: "Publications",
};

export const PERIOD_LABEL: Record<GoalPeriod, string> = {
  week: "this week",
  month: "this month",
  year: "this year",
};

export const PACE_LABEL: Record<Pace, string> = {
  ahead: "Ahead",
  on_track: "On track",
  behind: "Behind",
};

export function scopeLabel(
  goal: Goal,
  projectNames: Record<string, string>,
): string {
  if (goal.scope.kind === "all") return "All projects";
  return projectNames[goal.scope.project_id] ?? "A deleted project";
}

/** "Words · this week · Essays". */
export function cardTitle(
  goal: Goal,
  projectNames: Record<string, string>,
): string {
  return [
    METRIC_LABEL[goal.metric],
    PERIOD_LABEL[goal.period],
    scopeLabel(goal, projectNames),
  ].join(" · ");
}

/** A value in the goal's own unit: pages to one decimal place. */
export function valueText(metric: GoalMetric, n: number): string {
  return metric === "pages" ? formatPages(n) : formatCount(n);
}

/** "1,430 / 2,000", or "6.2 / 10 pages (1,550 words)" (spec §5). */
export function amountText(s: GoalStatus): string {
  const { metric } = s.goal;
  const target =
    metric === "pages" ? fmtTarget.format(s.target) : formatCount(s.target);
  const base = `${valueText(metric, s.progress)} / ${target}`;
  if (metric !== "pages") return base;
  return `${base} pages (${formatCount(s.words ?? 0)} words)`;
}

/** How full the bar is: it stops at 0 for negative totals (spec §4.2). */
export function fillFraction(s: GoalStatus): number {
  if (s.target <= 0) return s.progress > 0 ? 1 : 0;
  return Math.min(1, Math.max(0, s.progress / s.target));
}

/** "190/day to go"; nothing once met, or for publications. */
export function perDayText(s: GoalStatus): string | null {
  if (s.met || s.per_day_needed === null || s.per_day_needed <= 0) return null;
  if (s.goal.metric === "pages")
    return `${formatPages(Math.ceil(s.per_day_needed * 10) / 10)} pages/day to go`;
  // Rounded up to the next 10, so following it always gets there.
  return `${formatCount(Math.ceil(s.per_day_needed / 10) * 10)}/day to go`;
}

const STREAK_UNIT: Record<GoalPeriod, [string, string]> = {
  week: ["wk", "wks"],
  month: ["mo", "mos"],
  year: ["yr", "yrs"],
};

/** "×3 wks"; nothing without a streak. */
export function streakText(streak: number, period: GoalPeriod): string | null {
  if (streak <= 0) return null;
  const [one, many] = STREAK_UNIT[period];
  return `×${streak} ${streak === 1 ? one : many}`;
}

function parseDate(d: string): Date {
  const [y, m, day] = d.split("-").map(Number);
  return new Date(y, m - 1, day);
}

const WEEKDAYS: Weekday[] = [
  "sunday",
  "monday",
  "tuesday",
  "wednesday",
  "thursday",
  "friday",
  "saturday",
];

/** The first day of the period holding `today`, as the backend works it out. */
export function periodStart(
  today: string,
  period: GoalPeriod,
  weekStart: Weekday,
): string {
  const d = parseDate(today);
  if (period === "year") return localDate(new Date(d.getFullYear(), 0, 1));
  if (period === "month")
    return localDate(new Date(d.getFullYear(), d.getMonth(), 1));
  const back = (d.getDay() - WEEKDAYS.indexOf(weekStart) + 7) % 7;
  return localDate(new Date(d.getFullYear(), d.getMonth(), d.getDate() - back));
}

/** "Counting from Monday, 23 Nov" (spec §4.3). */
export function countingFrom(start: string): string {
  const d = parseDate(start);
  const weekday = d.toLocaleDateString("en-GB", { weekday: "long" });
  const day = d.toLocaleDateString("en-GB", { day: "numeric", month: "short" });
  return `Counting from ${weekday}, ${day}`;
}

/** "23–29 Nov", "30 Nov – 6 Dec", "Nov 2026" or "2026". */
export function periodRange(r: DateRange, period: GoalPeriod = "week"): string {
  const a = parseDate(r.start);
  const b = parseDate(r.end);
  if (period === "year") return String(a.getFullYear());
  if (period === "month")
    return a.toLocaleDateString("en-GB", { month: "short", year: "numeric" });
  const month = (d: Date) => d.toLocaleDateString("en-GB", { month: "short" });
  if (a.getMonth() === b.getMonth())
    return `${a.getDate()}–${b.getDate()} ${month(b)}`;
  return `${a.getDate()} ${month(a)} – ${b.getDate()} ${month(b)}`;
}

/** One-click presets for the empty state (spec §5). */
export const PRESETS = [500, 1000, 2000];

export interface Bar extends GoalPoint {
  x: number;
  y: number;
  width: number;
  height: number;
  /** Where the period's target line is drawn. */
  targetY: number;
  slotX: number;
  slotWidth: number;
}

export interface Geometry {
  bars: Bar[];
  baseline: number;
  plotHeight: number;
}

/** The thickest a bar gets, so the slot's leftover stays air. */
export const MAX_BAR = 24;
/** Room above the tallest bar for its label. */
const TOP = 14;

/** Bars from one baseline, scaled to the largest progress or target. */
export function chartGeometry(
  history: GoalPoint[],
  { width, height }: { width: number; height: number },
): Geometry {
  const baseline = height - 1;
  const plotHeight = baseline - TOP;
  const top = Math.max(
    1,
    ...history.map((p) => Math.max(p.progress, p.target)),
  );
  const slotWidth = width / Math.max(1, history.length);
  const barWidth = Math.min(MAX_BAR, slotWidth * 0.6);
  const scale = (v: number) => (Math.max(0, v) / top) * plotHeight;
  const bars = history.map((p, i) => {
    const h = scale(p.progress);
    const slotX = i * slotWidth;
    return {
      ...p,
      slotX,
      slotWidth,
      x: slotX + (slotWidth - barWidth) / 2,
      width: barWidth,
      height: h,
      y: baseline - h,
      targetY: baseline - scale(p.target),
    };
  });
  return { bars, baseline, plotHeight };
}

/** A column with a 4px rounded top, square at the baseline. */
export function barPath(b: Bar): string {
  if (b.height <= 0) return "";
  const r = Math.min(4, b.height, b.width / 2);
  const { x, y, width: w, height: h } = b;
  return [
    `M${x},${y + h}`,
    `V${y + r}`,
    `Q${x},${y} ${x + r},${y}`,
    `H${x + w - r}`,
    `Q${x + w},${y} ${x + w},${y + r}`,
    `V${y + h}`,
    "Z",
  ].join(" ");
}

interface Clock {
  now: () => number;
  later: (f: () => void, ms: number) => void;
}

const realClock: Clock = {
  now: () => Date.now(),
  later: (f, ms) => void setTimeout(f, ms),
};

/** Runs `fn` at most once per `ms`; calls in between collapse into one at the end. */
export function throttle(
  fn: () => void,
  ms: number,
  clock: Clock = realClock,
): () => void {
  let last = -Infinity;
  let pending = false;
  return () => {
    if (pending) return;
    const t = clock.now();
    if (t - last >= ms) {
      last = t;
      fn();
      return;
    }
    pending = true;
    clock.later(
      () => {
        pending = false;
        last = clock.now();
        fn();
      },
      last + ms - t,
    );
  };
}

/** The words of an adjustment: a positive whole number, negated to take away. */
export function wordDelta(text: string, remove: boolean): number | null {
  const t = text.trim();
  if (!/^\d+$/.test(t)) return null;
  const n = Number(t);
  if (n === 0) return null;
  return remove ? -n : n;
}

const reachedKey = (s: GoalStatus) => `${s.goal.id}@${s.period.start}`;

/**
 * Goals short of their target in `prev` and met in `next`, in the same
 * period. `seen` keeps each goal to one pop-up a period.
 */
export function newlyMet(
  prev: GoalStatus[] | null,
  next: GoalStatus[],
  seen: Set<string>,
): GoalStatus[] {
  if (!prev) return [];
  const short = new Set(prev.filter((s) => !s.met).map(reachedKey));
  const reached = next.filter(
    (s) =>
      s.met &&
      !s.goal.archived &&
      short.has(reachedKey(s)) &&
      !seen.has(reachedKey(s)),
  );
  for (const s of reached) seen.add(reachedKey(s));
  return reached;
}

/** "Words · this week · Essays: 2,000 / 2,000". */
export function reachedText(
  s: GoalStatus,
  projectNames: Record<string, string>,
): string {
  return `${cardTitle(s.goal, projectNames)}: ${amountText(s)}`;
}

/** A time of day as the reminder picker shows it. */
export interface TimeOfDay {
  /** 1 to 12. */
  hour: number;
  minute: number;
  pm: boolean;
}

/** "20:00" → 8:00 PM; an unreadable time reads as the default, 8 PM. */
export function toClock(time: string): TimeOfDay {
  const m = /^(\d{2}):(\d{2})$/.exec(time);
  const h = m ? Number(m[1]) : 20;
  const minute = m ? Number(m[2]) : 0;
  return { hour: h % 12 === 0 ? 12 : h % 12, minute, pm: h >= 12 };
}

/** 8:00 PM → "20:00". */
export function fromClock({ hour, minute, pm }: TimeOfDay): string {
  const h = (hour % 12) + (pm ? 12 : 0);
  return `${String(h).padStart(2, "0")}:${String(minute).padStart(2, "0")}`;
}
