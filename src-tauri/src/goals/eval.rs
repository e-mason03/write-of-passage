//! Goal progress, pace, streaks and history (Phase 4 spec §4).

use super::event::{CountMode, Goal, Metric, Scope};
use super::periods::{self, Period, Range};
use chrono::{Duration, NaiveDate, Weekday};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

pub const HISTORY: usize = 8;
/// Within this fraction below the expected amount still counts as on track.
const ON_TRACK: f64 = 0.10;

/// The settings evaluation depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    pub week_start: Weekday,
    pub count_external_edits: bool,
    pub count_drafts: bool,
    pub words_per_page: u32,
    pub daily_streak_threshold: u32,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            week_start: Weekday::Mon,
            count_external_edits: true,
            count_drafts: false,
            words_per_page: 250,
            daily_streak_threshold: 1,
        }
    }
}

/// Words not written to the log yet (the batch still open), added on top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extra {
    pub date: NaiveDate,
    pub project: String,
    pub external: bool,
    pub added: i64,
    pub removed: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    Ahead,
    OnTrack,
    Behind,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Point {
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub progress: f64,
    pub target: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GoalStatus {
    pub goal: Goal,
    pub period: Range,
    /// Words, pages (unrounded) or publications in the current period.
    pub progress: f64,
    /// For page goals, the words behind `progress`.
    pub words: Option<i64>,
    pub target: f64,
    pub remaining: f64,
    pub expected_now: f64,
    pub pace: Pace,
    /// Words or pages a day still needed; none for publications.
    pub per_day_needed: Option<f64>,
    pub streak: u32,
    pub met: bool,
    /// The last `HISTORY` periods, oldest first, the current one last.
    pub history: Vec<Point>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    pub today: NaiveDate,
    pub writing_streak: u32,
    /// Words added today (gross), across all projects.
    pub written_today: i64,
    pub goals: Vec<GoalStatus>,
}

fn created_date(g: &Goal) -> Option<NaiveDate> {
    chrono::DateTime::parse_from_rfc3339(&g.created)
        .ok()
        .map(|t| t.date_naive())
        .or_else(|| g.created.get(..10)?.parse().ok())
}

/// Day totals by project, read once for every goal in a status (spec §4.4).
/// Rows are per day and project, so five years stay small.
pub struct Data {
    /// (date, project, added, removed), after the external-edits rule.
    words: Vec<(NaiveDate, String, i64, i64)>,
    /// (date, project, count), after the drafts rule.
    pubs: Vec<(NaiveDate, String, i64)>,
}

fn date_rows<T>(
    conn: &Connection,
    sql: &str,
    row: impl Fn(&rusqlite::Row) -> rusqlite::Result<(String, T)>,
) -> rusqlite::Result<Vec<(NaiveDate, T)>> {
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map([], row)?;
    let mut out = Vec::new();
    for r in rows {
        let (d, v) = r?;
        if let Ok(d) = d.parse() {
            out.push((d, v));
        }
    }
    Ok(out)
}

impl Data {
    pub fn load(conn: &Connection, rules: &Rules, extra: &[Extra]) -> rusqlite::Result<Data> {
        let external = if rules.count_external_edits {
            ""
        } else {
            " WHERE source != 'external'"
        };
        let mut words: Vec<(NaiveDate, String, i64, i64)> = date_rows(
            conn,
            &format!(
                "SELECT date, project_id, SUM(added), SUM(removed) FROM daily_stats{external}
                 GROUP BY date, project_id"
            ),
            |r| Ok((r.get(0)?, (r.get::<_, String>(1)?, r.get(2)?, r.get(3)?))),
        )?
        .into_iter()
        .map(|(d, (p, a, b))| (d, p, a, b))
        .collect();
        for x in extra {
            if rules.count_external_edits || !x.external {
                words.push((x.date, x.project.clone(), x.added, x.removed));
            }
        }
        let drafts = if rules.count_drafts {
            ""
        } else {
            " WHERE draft = 0"
        };
        let pubs = date_rows(
            conn,
            &format!(
                "SELECT date, project_id, COUNT(*) FROM publications{drafts}
                 GROUP BY date, project_id"
            ),
            |r| Ok((r.get(0)?, (r.get::<_, String>(1)?, r.get(2)?))),
        )?
        .into_iter()
        .map(|(d, (p, n))| (d, p, n))
        .collect();
        Ok(Data { words, pubs })
    }

    /// Per-date (added, removed), or (count, 0) for publications, in a goal's scope.
    fn days(&self, g: &Goal) -> BTreeMap<NaiveDate, (i64, i64)> {
        let in_scope = |p: &str| match &g.scope {
            Scope::All => true,
            Scope::Project { project_id } => project_id == p,
        };
        let mut out: BTreeMap<NaiveDate, (i64, i64)> = BTreeMap::new();
        if g.metric == Metric::Publications {
            for (d, p, n) in &self.pubs {
                if in_scope(p) {
                    out.entry(*d).or_default().0 += n;
                }
            }
        } else {
            for (d, p, a, r) in &self.words {
                if in_scope(p) {
                    let e = out.entry(*d).or_default();
                    e.0 += a;
                    e.1 += r;
                }
            }
        }
        out
    }
}

/// The words a goal counts from a day's added and removed.
fn words_of(g: &Goal, (added, removed): (i64, i64)) -> i64 {
    match g.count_mode {
        CountMode::Net => added - removed,
        CountMode::Gross => added,
    }
}

/// The value of a goal's metric over one period, and the words behind it.
fn value_in(
    g: &Goal,
    rules: &Rules,
    days: &BTreeMap<NaiveDate, (i64, i64)>,
    r: Range,
) -> (f64, i64) {
    let mut words = 0i64;
    let mut count = 0i64;
    for v in days.range(r.start..=r.end).map(|(_, v)| v) {
        words += words_of(g, *v);
        count += v.0;
    }
    match g.metric {
        Metric::Words => (words as f64, words),
        Metric::Pages => (words as f64 / f64::from(rules.words_per_page.max(1)), words),
        Metric::Publications => (count as f64, 0),
    }
}

pub fn evaluate(g: &Goal, rules: &Rules, today: NaiveDate, data: &Data) -> GoalStatus {
    let ws = rules.week_start;
    let current = periods::containing(today, g.period, ws);
    let history = periods::last_n(today, g.period, ws, HISTORY);
    // Streaks count from the period the goal was created in.
    let first = created_date(g)
        .map(|c| periods::containing(c.min(today), g.period, ws))
        .unwrap_or(current);
    let days = data.days(g);

    let (progress, words) = value_in(g, rules, &days, current);
    let target = g.target_for(&current.start.to_string());
    let met = progress >= target;
    let elapsed = (today - current.start).num_days() + 1;
    let total = current.days();
    let expected_now = target * elapsed as f64 / total as f64;
    let pace = if progress >= expected_now {
        Pace::Ahead
    } else if progress >= expected_now * (1.0 - ON_TRACK) {
        Pace::OnTrack
    } else {
        Pace::Behind
    };
    let remaining = (target - progress).max(0.0);
    let left = (current.end - today).num_days() + 1;
    let per_day_needed = (g.metric != Metric::Publications).then_some(remaining / left as f64);

    let mut streak = 0u32;
    let mut r = periods::previous(current, g.period, ws);
    while r.start >= first.start {
        let (v, _) = value_in(g, rules, &days, r);
        if v < g.target_for(&r.start.to_string()) {
            break;
        }
        streak += 1;
        r = periods::previous(r, g.period, ws);
    }
    if met {
        streak += 1;
    }

    let history = history
        .into_iter()
        .map(|r| Point {
            start: r.start,
            end: r.end,
            progress: value_in(g, rules, &days, r).0,
            target: g.target_for(&r.start.to_string()),
        })
        .collect();

    GoalStatus {
        goal: g.clone(),
        period: current,
        progress,
        words: (g.metric == Metric::Pages).then_some(words),
        target,
        remaining,
        expected_now,
        pace,
        per_day_needed,
        streak,
        met,
        history,
    }
}

/// Consecutive days with at least the threshold of words added (gross), across
/// all projects. Today counts once it's reached; missing it so far breaks nothing.
pub fn writing_streak(rules: &Rules, today: NaiveDate, data: &Data) -> (u32, i64) {
    let mut added: HashMap<NaiveDate, i64> = HashMap::new();
    for (d, _, a, _) in &data.words {
        *added.entry(*d).or_default() += a;
    }
    let threshold = i64::from(rules.daily_streak_threshold.max(1));
    let written_today = added.get(&today).copied().unwrap_or(0);
    let mut day = today;
    let mut streak = u32::from(written_today >= threshold);
    loop {
        day -= Duration::days(1);
        if added.get(&day).copied().unwrap_or(0) < threshold {
            break;
        }
        streak += 1;
    }
    (streak, written_today)
}

pub fn status(
    conn: &Connection,
    goals: &[Goal],
    rules: &Rules,
    today: NaiveDate,
    extra: &[Extra],
) -> rusqlite::Result<Status> {
    let data = Data::load(conn, rules, extra)?;
    let (writing_streak, written_today) = writing_streak(rules, today, &data);
    Ok(Status {
        today,
        writing_streak,
        written_today,
        goals: goals
            .iter()
            .map(|g| evaluate(g, rules, today, &data))
            .collect(),
    })
}

/// "So far this week": progress of a goal that isn't saved yet.
pub fn preview(
    conn: &Connection,
    g: &Goal,
    rules: &Rules,
    today: NaiveDate,
    extra: &[Extra],
) -> rusqlite::Result<f64> {
    let current = periods::containing(today, g.period, rules.week_start);
    let days = Data::load(conn, rules, extra)?.days(g);
    Ok(value_in(g, rules, &days, current).0)
}

pub fn period_start(today: NaiveDate, p: Period, rules: &Rules) -> NaiveDate {
    periods::containing(today, p, rules.week_start).start
}
