//! Goal budgets (Phase 4 spec §2.4, §8): five years of daily 2-hour sessions
//! (about 250,000 lines) replay in under 2 seconds, and `goals_status` with 10
//! goals returns in under 20 ms. Run in release mode:
//! `cargo test --release --test goals_budget -- --ignored`

use chrono::{Duration as Days, NaiveDate};
use std::io::Write;
use std::time::{Duration, Instant};
use wop_lib::goals::eval::{self, Rules};
use wop_lib::goals::event::{Body, Event, Goal, Metric, Scope, Source};
use wop_lib::goals::periods::Period;
use wop_lib::goals::{log, stats};
use wop_lib::storage::index::Index;

const PROJECTS: [&str; 3] = ["p-essays", "p-novel", "p-notes"];

fn goal(i: usize, metric: Metric, period: Period, scope: Scope) -> Event {
    let created = "2021-01-01T00:00:00Z".to_string();
    Event {
        v: 1,
        id: format!("set-{i}"),
        ts: created.clone(),
        body: Body::GoalSet {
            goal: Goal {
                id: format!("g{i}"),
                metric,
                period,
                target: 500.0,
                scope,
                count_mode: Default::default(),
                target_changes: vec![],
                created,
                archived: None,
            },
        },
    }
}

#[test]
#[ignore = "release-mode budget"]
fn five_years_replay_and_evaluate_within_budget() {
    let dir = tempfile::tempdir().unwrap();
    let path = log::path(dir.path(), "dev");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut out = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
    let mut lines = 0usize;
    let mut i = 0usize;
    let start = NaiveDate::from_ymd_opt(2021, 1, 1).unwrap();
    let days = 5 * 365;
    for g in 0..10 {
        let (metric, period) = [
            (Metric::Words, Period::Week),
            (Metric::Words, Period::Month),
            (Metric::Words, Period::Year),
            (Metric::Pages, Period::Week),
            (Metric::Publications, Period::Month),
        ][g % 5];
        let scope = if g < 5 {
            Scope::All
        } else {
            Scope::Project {
                project_id: PROJECTS[g % 3].into(),
            }
        };
        writeln!(
            out,
            "{}",
            serde_json::to_string(&goal(g, metric, period, scope)).unwrap()
        )
        .unwrap();
        lines += 1;
    }
    for d in 0..days {
        let date = (start + Days::days(d)).to_string();
        // A 2-hour session, one combined event a minute.
        for m in 0..120 {
            i += 1;
            let e = Event {
                v: 1,
                id: format!("e{i}"),
                ts: format!("{date}T20:{:02}:00Z", m % 60),
                body: Body::Words {
                    date: date.clone(),
                    tz: "UTC".into(),
                    doc: format!("doc-{}", m % 7),
                    project: PROJECTS[m % 3].into(),
                    added: 20 + (m as u32 % 13),
                    removed: m as u32 % 5,
                    source: Source::Editor,
                },
            };
            writeln!(out, "{}", serde_json::to_string(&e).unwrap()).unwrap();
            lines += 1;
        }
    }
    out.flush().unwrap();
    drop(out);
    assert!(lines > 200_000, "{lines}");

    let mut conn = Index::memory_connection();
    let t = Instant::now();
    let caught = stats::rebuild(&mut conn, dir.path()).unwrap();
    let replay = t.elapsed();
    assert_eq!(caught.applied, lines);
    println!("replayed {lines} lines in {replay:?}");
    assert!(replay < Duration::from_secs(2), "replay took {replay:?}");

    let goals = stats::goals(&conn).unwrap();
    assert_eq!(goals.len(), 10);
    let today = start + Days::days(days - 1);
    let rules = Rules::default();
    let mut times: Vec<Duration> = (0..21)
        .map(|_| {
            let t = Instant::now();
            let s = eval::status(&conn, &goals, &rules, today, &[]).unwrap();
            assert_eq!(s.goals.len(), 10);
            t.elapsed()
        })
        .collect();
    times.sort();
    let median = times[times.len() / 2];
    println!("goals_status median {median:?}");
    assert!(
        median < Duration::from_millis(20),
        "goals_status took {median:?}"
    );
}
