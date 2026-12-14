//! `daily_stats`, `publications` and `goals`: a cache of the event logs
//! (Phase 4 spec §2.4, §3). New lines are applied as they're appended; a
//! rebuild replays every log from the start.

use super::event::{Body, Event, Goal};
use super::log;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::path::Path;

/// Applies one event. Order doesn't matter between devices: goal edits are
/// settled by time, and revokes are remembered for entries read later.
pub fn apply(tx: &Transaction, device: &str, e: &Event) -> rusqlite::Result<()> {
    match &e.body {
        Body::Words {
            date,
            doc,
            project,
            added,
            removed,
            source,
            ..
        } => add_words(
            tx,
            date,
            project,
            doc,
            source.as_str(),
            i64::from(*added),
            i64::from(*removed),
        ),
        Body::ManualWords {
            date,
            project,
            delta,
            note,
            paste,
            ..
        } => {
            if revoked(tx, &e.id)? {
                return Ok(());
            }
            let kind = if *paste { "paste" } else { "words" };
            let fresh = tx.execute(
                "INSERT OR IGNORE INTO manual_entries (id, kind, ts, date, project_id, delta, note)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![e.id, kind, e.ts, date, project, delta, note],
            )?;
            if fresh == 0 {
                return Ok(());
            }
            let (a, r) = split(kind, *delta);
            add_words(tx, date, project, "", "manual", a, r)
        }
        Body::ManualPublication {
            date,
            project,
            title,
            url,
            note,
            ..
        } => {
            if revoked(tx, &e.id)? {
                return Ok(());
            }
            tx.execute(
                "INSERT OR IGNORE INTO manual_entries (id, kind, ts, date, project_id, title, url, note)
                 VALUES (?1, 'publication', ?2, ?3, ?4, ?5, ?6, ?7)",
                params![e.id, e.ts, date, project, title, url, note],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO publications (id, date, ts, project_id, kind, title, url)
                 VALUES (?1, ?2, ?3, ?4, 'manual', ?5, ?6)",
                params![e.id, date, e.ts, project, title, url],
            )?;
            Ok(())
        }
        Body::Publication {
            date,
            project,
            status,
            remote_status,
            target_id,
            title,
            url,
        } => {
            if status != "success" {
                return Ok(());
            }
            tx.execute(
                "INSERT OR IGNORE INTO publications (id, date, ts, project_id, kind, target_id, title, url, draft)
                 VALUES (?1, ?2, ?3, ?4, 'target', ?5, ?6, ?7, ?8)",
                params![
                    e.id,
                    date,
                    e.ts,
                    project,
                    target_id,
                    title,
                    url,
                    remote_status.as_deref() == Some("draft")
                ],
            )?;
            Ok(())
        }
        Body::GoalSet { goal } => {
            let current: Option<(String, String, bool)> = tx
                .query_row(
                    "SELECT set_ts, set_device, deleted FROM goals WHERE id = ?1",
                    [&goal.id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let wins = match &current {
                None => true,
                Some((_, _, true)) => false,
                // The latest edit wins; ties go to the larger device id, and on
                // one device to the later line.
                Some((ts, dev, false)) => (&e.ts, device) >= (ts, dev.as_str()),
            };
            if wins {
                let json = serde_json::to_string(goal)
                    .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
                tx.execute(
                    "INSERT INTO goals (id, definition, set_ts, set_device, deleted)
                     VALUES (?1, ?2, ?3, ?4, 0)
                     ON CONFLICT(id) DO UPDATE SET definition = excluded.definition,
                        set_ts = excluded.set_ts, set_device = excluded.set_device",
                    params![goal.id, json, e.ts, device],
                )?;
            }
            Ok(())
        }
        Body::GoalDeleted { goal_id } => {
            tx.execute(
                "INSERT INTO goals (id, definition, set_ts, set_device, deleted)
                 VALUES (?1, NULL, ?2, ?3, 1)
                 ON CONFLICT(id) DO UPDATE SET deleted = 1",
                params![goal_id, e.ts, device],
            )?;
            Ok(())
        }
        Body::Revoke { event_id } => {
            let fresh = tx.execute(
                "INSERT OR IGNORE INTO revoked (event_id) VALUES (?1)",
                [event_id],
            )?;
            if fresh == 0 {
                return Ok(());
            }
            let entry: Option<(String, String, String, Option<i64>)> = tx
                .query_row(
                    "SELECT kind, date, project_id, delta FROM manual_entries WHERE id = ?1",
                    [event_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;
            tx.execute("DELETE FROM manual_entries WHERE id = ?1", [event_id])?;
            match entry {
                Some((kind, date, project, Some(delta))) if kind != "publication" => {
                    let (a, r) = split(&kind, delta);
                    add_words(tx, &date, &project, "", "manual", -a, -r)
                }
                Some(_) => {
                    tx.execute("DELETE FROM publications WHERE id = ?1", [event_id])?;
                    Ok(())
                }
                None => Ok(()),
            }
        }
    }
}

/// A manual delta as (added, removed): negative ones are stored as removed,
/// except an uncounted paste, which takes back what was added.
fn split(kind: &str, delta: i64) -> (i64, i64) {
    if delta >= 0 || kind == "paste" {
        (delta, 0)
    } else {
        (0, -delta)
    }
}

fn revoked(tx: &Transaction, id: &str) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT 1 FROM revoked WHERE event_id = ?1",
        [id],
        |_| Ok(()),
    )
    .optional()
    .map(|r| r.is_some())
}

fn add_words(
    tx: &Transaction,
    date: &str,
    project: &str,
    doc: &str,
    source: &str,
    added: i64,
    removed: i64,
) -> rusqlite::Result<()> {
    tx.prepare_cached(
        "INSERT INTO daily_stats (date, project_id, doc_id, source, added, removed)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(date, project_id, doc_id, source) DO UPDATE SET
            added = added + excluded.added, removed = removed + excluded.removed",
    )?
    .execute(params![date, project, doc, source, added, removed])?;
    Ok(())
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CaughtUp {
    pub applied: usize,
    pub corrupt: usize,
    pub rebuilt: bool,
}

/// Applies whatever every log has gained since it was last read. A log that
/// shrank or disappeared (restored, or deleted by hand) means a full replay.
pub fn catch_up(conn: &mut Connection, root: &Path) -> rusqlite::Result<CaughtUp> {
    let logs = log::all(root);
    let cursors: Vec<(String, i64)> = conn
        .prepare("SELECT device_id, byte_offset FROM log_cursor")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let stale = cursors.iter().any(|(dev, off)| {
        logs.iter()
            .find(|(d, _)| d == dev)
            .is_none_or(|(_, p)| log::len(p) < *off as u64)
    });
    if stale {
        let mut out = rebuild(conn, root)?;
        out.rebuilt = true;
        return Ok(out);
    }
    let mut out = CaughtUp::default();
    for (device, path) in logs {
        let offset = cursors
            .iter()
            .find(|(d, _)| *d == device)
            .map_or(0, |(_, o)| *o as u64);
        let chunk = log::read_from(&path, offset).map_err(|e| {
            rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(10), Some(e.to_string()))
        })?;
        if chunk.offset == offset {
            continue;
        }
        let tx = conn.transaction()?;
        for e in &chunk.events {
            apply(&tx, &device, e)?;
        }
        tx.execute(
            "INSERT INTO log_cursor (device_id, byte_offset) VALUES (?1, ?2)
             ON CONFLICT(device_id) DO UPDATE SET byte_offset = excluded.byte_offset",
            params![device, chunk.offset as i64],
        )?;
        tx.commit()?;
        out.applied += chunk.events.len();
        out.corrupt += chunk.corrupt;
    }
    Ok(out)
}

/// Empties the goal tables and replays every log from the start.
pub fn rebuild(conn: &mut Connection, root: &Path) -> rusqlite::Result<CaughtUp> {
    conn.execute_batch(
        "DELETE FROM daily_stats; DELETE FROM publications; DELETE FROM goals;
         DELETE FROM log_cursor; DELETE FROM manual_entries; DELETE FROM revoked;",
    )?;
    catch_up(conn, root)
}

/// Goals that weren't deleted, archived ones included.
pub fn goals(conn: &Connection) -> rusqlite::Result<Vec<Goal>> {
    let mut stmt = conn.prepare(
        "SELECT definition FROM goals WHERE deleted = 0 AND definition IS NOT NULL ORDER BY id",
    )?;
    let defs: Vec<String> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out: Vec<Goal> = defs
        .iter()
        .filter_map(|d| serde_json::from_str(d).ok())
        .collect();
    out.sort_by(|a, b| a.created.cmp(&b.created).then(a.id.cmp(&b.id)));
    Ok(out)
}

pub fn goal(conn: &Connection, id: &str) -> rusqlite::Result<Option<Goal>> {
    Ok(goals(conn)?.into_iter().find(|g| g.id == id))
}

/// A manual entry, for Settings → Goals → Entries.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Entry {
    pub id: String,
    pub kind: String,
    pub ts: String,
    pub date: String,
    pub project_id: String,
    pub delta: Option<i64>,
    pub title: Option<String>,
    pub url: Option<String>,
    pub note: String,
}

pub fn entries(conn: &Connection) -> rusqlite::Result<Vec<Entry>> {
    let mut stmt = conn.prepare(
        "SELECT id, kind, ts, date, project_id, delta, title, url, note FROM manual_entries
         ORDER BY date DESC, ts DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Entry {
            id: r.get(0)?,
            kind: r.get(1)?,
            ts: r.get(2)?,
            date: r.get(3)?,
            project_id: r.get(4)?,
            delta: r.get(5)?,
            title: r.get(6)?,
            url: r.get(7)?,
            note: r.get(8)?,
        })
    })?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goals::event::Source;
    use crate::storage::index::Index;

    fn ev(id: &str, ts: &str, body: Body) -> Event {
        Event {
            v: 1,
            id: id.into(),
            ts: ts.into(),
            body,
        }
    }

    fn words(id: &str, date: &str, added: u32, removed: u32) -> Event {
        ev(
            id,
            "2026-11-27T10:00:00Z",
            Body::Words {
                date: date.into(),
                tz: "UTC".into(),
                doc: "d".into(),
                project: "p".into(),
                added,
                removed,
                source: Source::Editor,
            },
        )
    }

    fn manual(id: &str, delta: i64) -> Event {
        ev(
            id,
            "2026-11-27T10:00:00Z",
            Body::ManualWords {
                date: "2026-11-27".into(),
                tz: "UTC".into(),
                project: "p".into(),
                delta,
                note: String::new(),
                paste: false,
            },
        )
    }

    fn revoke(id: &str, target: &str) -> Event {
        ev(
            id,
            "2026-11-27T11:00:00Z",
            Body::Revoke {
                event_id: target.into(),
            },
        )
    }

    fn run(conn: &mut Connection, device: &str, events: &[Event]) {
        let tx = conn.transaction().unwrap();
        for e in events {
            apply(&tx, device, e).unwrap();
        }
        tx.commit().unwrap();
    }

    fn totals(conn: &Connection) -> (i64, i64) {
        conn.query_row(
            "SELECT COALESCE(SUM(added), 0), COALESCE(SUM(removed), 0) FROM daily_stats",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    }

    fn goal_json(id: &str, target: f64) -> Goal {
        serde_json::from_value(serde_json::json!({
            "id": id, "metric": "words", "period": "week", "target": target,
            "scope": {"kind": "all"}, "created": "2026-11-01T00:00:00Z"
        }))
        .unwrap()
    }

    #[test]
    fn words_sum_per_day_and_document() {
        let mut c = Index::memory_connection();
        run(
            &mut c,
            "a",
            &[
                words("1", "2026-11-27", 10, 2),
                words("2", "2026-11-27", 5, 0),
            ],
        );
        assert_eq!(totals(&c), (15, 2));
        let rows: i64 = c
            .query_row("SELECT COUNT(*) FROM daily_stats", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 1);
    }

    #[test]
    fn manual_words_and_their_revokes_in_either_order() {
        let mut c = Index::memory_connection();
        run(&mut c, "a", &[manual("m1", -200), manual("m2", 50)]);
        assert_eq!(totals(&c), (50, 200));
        assert_eq!(entries(&c).unwrap().len(), 2);
        run(&mut c, "a", &[revoke("r1", "m1")]);
        assert_eq!(totals(&c), (50, 0));
        assert_eq!(entries(&c).unwrap().len(), 1);
        // A revoke twice, or of an entry read later, changes nothing more.
        run(
            &mut c,
            "a",
            &[revoke("r2", "m1"), revoke("r3", "m3"), manual("m3", 9)],
        );
        assert_eq!(totals(&c), (50, 0));
    }

    #[test]
    fn manual_publications_count_until_revoked() {
        let mut c = Index::memory_connection();
        let p = ev(
            "pub1",
            "2026-11-27T10:00:00Z",
            Body::ManualPublication {
                date: "2026-11-26".into(),
                tz: "UTC".into(),
                project: "p".into(),
                title: "On Walking".into(),
                url: None,
                note: String::new(),
                attempt_id: None,
            },
        );
        run(&mut c, "a", &[p]);
        let count = |c: &Connection| -> i64 {
            c.query_row("SELECT COUNT(*) FROM publications", [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(count(&c), 1);
        run(&mut c, "a", &[revoke("r", "pub1")]);
        assert_eq!(count(&c), 0);
        assert!(entries(&c).unwrap().is_empty());
    }

    #[test]
    fn only_successful_target_publications_count_and_drafts_are_marked() {
        let mut c = Index::memory_connection();
        let publ = |id: &str, status: &str, remote: &str| {
            ev(
                id,
                "2026-11-27T10:00:00Z",
                Body::Publication {
                    date: "2026-11-27".into(),
                    project: "p".into(),
                    status: status.into(),
                    remote_status: Some(remote.into()),
                    target_id: Some("t".into()),
                    title: None,
                    url: None,
                },
            )
        };
        run(
            &mut c,
            "a",
            &[
                publ("1", "success", "publish"),
                publ("2", "success", "draft"),
                publ("3", "failed", "publish"),
            ],
        );
        let drafts: Vec<(String, bool)> = c
            .prepare("SELECT id, draft FROM publications ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(drafts, vec![("1".into(), false), ("2".into(), true)]);
    }

    #[test]
    fn the_latest_goal_edit_wins_and_a_delete_is_final() {
        let mut c = Index::memory_connection();
        let set = |id: &str, ts: &str, target: f64| {
            ev(
                id,
                ts,
                Body::GoalSet {
                    goal: goal_json("g", target),
                },
            )
        };
        // Read out of order: the later edit still wins.
        run(&mut c, "b", &[set("2", "2026-11-28T00:00:00Z", 3000.0)]);
        run(&mut c, "a", &[set("1", "2026-11-27T00:00:00Z", 1000.0)]);
        assert_eq!(goal(&c, "g").unwrap().unwrap().target, 3000.0);
        // Two edits in the same second: the larger device id wins.
        run(&mut c, "a", &[set("3", "2026-11-29T00:00:00Z", 1.0)]);
        run(&mut c, "c", &[set("4", "2026-11-29T00:00:00Z", 2.0)]);
        run(&mut c, "a", &[set("5", "2026-11-29T00:00:00Z", 3.0)]);
        assert_eq!(goal(&c, "g").unwrap().unwrap().target, 2.0);
        let del = ev(
            "6",
            "2026-11-29T01:00:00Z",
            Body::GoalDeleted {
                goal_id: "g".into(),
            },
        );
        run(&mut c, "a", &[del, set("7", "2026-12-01T00:00:00Z", 9.0)]);
        assert!(goals(&c).unwrap().is_empty());
    }

    #[test]
    fn catch_up_reads_new_lines_and_rebuilds_when_a_log_shrinks_or_goes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut c = Index::memory_connection();
        let mut w = log::Writer::open(&log::path(root, "dev")).unwrap();
        w.append(&words("1", "2026-11-27", 10, 0)).unwrap();
        assert_eq!(catch_up(&mut c, root).unwrap().applied, 1);
        w.append(&words("2", "2026-11-27", 5, 0)).unwrap();
        let out = catch_up(&mut c, root).unwrap();
        assert_eq!((out.applied, out.rebuilt), (1, false));
        assert_eq!(totals(&c), (15, 0));
        assert_eq!(catch_up(&mut c, root).unwrap().applied, 0);

        // A restored (shorter) log replaces what came from the longer one.
        drop(w);
        let mut w = {
            std::fs::remove_file(log::path(root, "dev")).unwrap();
            log::Writer::open(&log::path(root, "dev")).unwrap()
        };
        w.append(&words("3", "2026-11-27", 1, 0)).unwrap();
        let out = catch_up(&mut c, root).unwrap();
        assert!(out.rebuilt);
        assert_eq!(totals(&c), (1, 0));

        // A second device's log is read too; deleting it drops its words.
        let mut other = log::Writer::open(&log::path(root, "other")).unwrap();
        other.append(&words("4", "2026-11-28", 7, 0)).unwrap();
        catch_up(&mut c, root).unwrap();
        assert_eq!(totals(&c), (8, 0));
        std::fs::remove_file(log::path(root, "other")).unwrap();
        assert!(catch_up(&mut c, root).unwrap().rebuilt);
        assert_eq!(totals(&c), (1, 0));
    }
}
