//! The end-of-day reminder (Phase 4 spec §6). It fires only while the app runs.

use super::eval::{Pace, Status};
use super::event::{Metric, Scope};
use super::periods::Period;
use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use std::collections::HashMap;

/// Whether the reminder time passed between two checks, and it hasn't fired today.
pub fn due(
    prev: NaiveDateTime,
    now: NaiveDateTime,
    at: NaiveTime,
    fired_on: Option<NaiveDate>,
) -> bool {
    let today = now.date();
    if fired_on == Some(today) || now < prev {
        return false;
    }
    let when = today.and_time(at);
    prev < when && when <= now
}

fn plural(n: i64, one: &str) -> String {
    let n_str = format_thousands(n);
    if n == 1 {
        format!("{n_str} {one}")
    } else {
        format!("{n_str} {one}s")
    }
}

fn format_thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("−{out}") } else { out }
}

/// What to say, if anything: the first weekly word or page goal that's behind,
/// else a nudge when nothing has been written today.
pub fn message(status: &Status, project_names: &HashMap<String, String>) -> Option<String> {
    let behind = status.goals.iter().find(|g| {
        g.goal.archived.is_none()
            && g.goal.period == Period::Week
            && g.goal.metric != Metric::Publications
            && g.pace == Pace::Behind
    });
    if let Some(g) = behind {
        let short = (g.expected_now - g.progress).max(0.0);
        let amount = match g.goal.metric {
            Metric::Pages => {
                let pages = (short * 10.0).ceil() / 10.0;
                if (pages - 1.0).abs() < f64::EPSILON {
                    "1 page".to_string()
                } else {
                    format!("{pages:.1} pages")
                }
            }
            _ => plural(short.ceil() as i64, "word"),
        };
        let scope = match &g.goal.scope {
            Scope::All => String::new(),
            Scope::Project { project_id } => project_names
                .get(project_id)
                .map(|n| format!(" for {n}"))
                .unwrap_or_default(),
        };
        return Some(format!("You're {amount} behind your weekly goal{scope}."));
    }
    (status.written_today <= 0)
        .then(|| "You haven't written anything today. A few words keep the streak going.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goals::eval::GoalStatus;
    use crate::goals::event::{CountMode, Goal};
    use crate::goals::periods::Range;

    fn dt(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    fn at(s: &str) -> NaiveTime {
        NaiveTime::parse_from_str(s, "%H:%M").unwrap()
    }

    #[test]
    fn fires_once_when_the_time_passes() {
        let t = at("20:00");
        assert!(due(dt("2026-11-27 19:59"), dt("2026-11-27 20:00"), t, None));
        assert!(!due(
            dt("2026-11-27 19:58"),
            dt("2026-11-27 19:59"),
            t,
            None
        ));
        // Opened after the time: nothing until tomorrow.
        assert!(!due(
            dt("2026-11-27 21:00"),
            dt("2026-11-27 21:01"),
            t,
            None
        ));
        let today = "2026-11-27".parse().ok();
        assert!(!due(
            dt("2026-11-27 19:59"),
            dt("2026-11-27 20:00"),
            t,
            today
        ));
        // A clock set back doesn't fire it.
        assert!(!due(
            dt("2026-11-27 21:00"),
            dt("2026-11-27 19:00"),
            t,
            None
        ));
    }

    fn status(written_today: i64, goals: Vec<GoalStatus>) -> Status {
        Status {
            today: "2026-11-27".parse().unwrap(),
            writing_streak: 0,
            written_today,
            goals,
        }
    }

    fn weekly(metric: Metric, pace: Pace, progress: f64, expected: f64) -> GoalStatus {
        let d: NaiveDate = "2026-11-23".parse().unwrap();
        GoalStatus {
            goal: Goal {
                id: "g".into(),
                metric,
                period: Period::Week,
                target: 2000.0,
                scope: Scope::Project {
                    project_id: "p".into(),
                },
                count_mode: CountMode::Net,
                target_changes: vec![],
                created: "2026-11-01T00:00:00Z".into(),
                archived: None,
            },
            period: Range { start: d, end: d },
            progress,
            words: None,
            target: 2000.0,
            remaining: 0.0,
            expected_now: expected,
            pace,
            per_day_needed: None,
            streak: 0,
            met: false,
            history: vec![],
        }
    }

    #[test]
    fn says_how_far_behind_a_weekly_goal_is() {
        let names = HashMap::from([("p".to_string(), "Essays".to_string())]);
        let s = status(
            50,
            vec![weekly(Metric::Words, Pace::Behind, 1000.0, 1400.0)],
        );
        assert_eq!(
            message(&s, &names).unwrap(),
            "You're 400 words behind your weekly goal for Essays."
        );
        let s = status(50, vec![weekly(Metric::Pages, Pace::Behind, 2.0, 3.25)]);
        assert_eq!(
            message(&s, &names).unwrap(),
            "You're 1.3 pages behind your weekly goal for Essays."
        );
    }

    #[test]
    fn nudges_only_when_nothing_was_written_and_nothing_is_behind() {
        let names = HashMap::new();
        let on_track = weekly(Metric::Words, Pace::OnTrack, 1300.0, 1400.0);
        assert!(message(&status(10, vec![on_track.clone()]), &names).is_none());
        assert!(message(&status(0, vec![on_track]), &names).is_some());
        let mut monthly = weekly(Metric::Words, Pace::Behind, 0.0, 100.0);
        monthly.goal.period = Period::Month;
        assert!(message(&status(10, vec![monthly]), &names).is_none());
        let mut archived = weekly(Metric::Words, Pace::Behind, 0.0, 100.0);
        archived.goal.archived = Some("2026-11-20T00:00:00Z".into());
        assert!(message(&status(10, vec![archived]), &names).is_none());
    }
}
