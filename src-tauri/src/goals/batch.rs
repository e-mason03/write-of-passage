//! Combines `words` events per document for up to a minute, so autosave every
//! 2 seconds doesn't write thousands of lines (Phase 4 spec §2.3).

use super::event::{Body, Source};
use chrono::{DateTime, NaiveDate, Utc};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const WINDOW: Duration = Duration::from_secs(60);

/// When something happened: the instant, and the local date and zone then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    pub ts: DateTime<Utc>,
    pub date: NaiveDate,
    pub tz: String,
}

impl Stamp {
    /// Now, in the system's zone at this moment (spec §7: recomputed per event).
    pub fn now() -> Stamp {
        let local = chrono::Local::now();
        Stamp {
            ts: local.with_timezone(&Utc),
            date: local.date_naive(),
            tz: zone_name(
                std::env::var("TZ").ok().as_deref(),
                iana_time_zone::get_timezone().ok(),
            ),
        }
    }

    pub fn ts_string(&self) -> String {
        self.ts.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    }
}

/// The zone's name for the log. `TZ` wins when it names a zone, as it does
/// for the date; `iana_time_zone` only reads the system's zone.
fn zone_name(tz_env: Option<&str>, system: Option<String>) -> String {
    let named = tz_env.and_then(|v| {
        let v = v.strip_prefix(':').unwrap_or(v);
        let v = v.rsplit_once("zoneinfo/").map_or(v, |(_, name)| name);
        let part_ok = |p: &str| {
            !p.is_empty()
                && p != ".."
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_-+".contains(c))
        };
        let parts: Vec<&str> = v.split('/').collect();
        (v == "UTC" || (parts.len() >= 2 && parts.iter().all(|p| part_ok(p))))
            .then(|| v.to_string())
    });
    named.or(system).unwrap_or_else(|| "UTC".into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub doc: String,
    pub project: String,
    pub added: u32,
    pub removed: u32,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub change: Change,
    pub stamp: Stamp,
    started: Instant,
}

impl Pending {
    pub fn body(&self) -> Body {
        Body::Words {
            date: self.stamp.date.to_string(),
            tz: self.stamp.tz.clone(),
            doc: self.change.doc.clone(),
            project: self.change.project.clone(),
            added: self.change.added,
            removed: self.change.removed,
            source: self.change.source,
        }
    }
}

#[derive(Debug, Default)]
pub struct Batcher {
    pending: HashMap<String, Pending>,
    /// Batches whose write failed, tried again first.
    retry: Vec<Pending>,
}

impl Batcher {
    /// Adds a change. Returns the document's earlier batch if this one can't
    /// join it: a new local date, project or source.
    pub fn add(&mut self, change: Change, stamp: Stamp, now: Instant) -> Option<Pending> {
        let mut done = None;
        if let Some(p) = self.pending.get_mut(&change.doc) {
            let joins = p.stamp.date == stamp.date
                && p.change.project == change.project
                && p.change.source == change.source;
            if joins {
                p.change.added += change.added;
                p.change.removed += change.removed;
                p.stamp.ts = p.stamp.ts.max(stamp.ts);
                p.stamp.tz = stamp.tz;
                return None;
            }
            done = self.pending.remove(&change.doc);
        }
        self.pending.insert(
            change.doc.clone(),
            Pending {
                change,
                stamp,
                started: now,
            },
        );
        done
    }

    /// Takes back batches that couldn't be written.
    pub fn put_back(&mut self, batches: Vec<Pending>) {
        self.retry.extend(batches);
    }

    /// Batches at least `WINDOW` old, oldest first, after any put back.
    pub fn due(&mut self, now: Instant) -> Vec<Pending> {
        let ids: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, p)| now.saturating_duration_since(p.started) >= WINDOW)
            .map(|(id, _)| id.clone())
            .collect();
        let mut out: Vec<Pending> = ids
            .iter()
            .filter_map(|id| self.pending.remove(id))
            .collect();
        out.sort_by_key(|p| p.stamp.ts);
        let mut all = std::mem::take(&mut self.retry);
        all.extend(out);
        all
    }

    pub fn drain(&mut self) -> Vec<Pending> {
        let mut out: Vec<Pending> = self.pending.drain().map(|(_, p)| p).collect();
        out.sort_by_key(|p| p.stamp.ts);
        let mut all = std::mem::take(&mut self.retry);
        all.extend(out);
        all
    }

    /// What's waiting, so progress can include it before it's written.
    pub fn pending(&self) -> impl Iterator<Item = &Pending> {
        self.retry.iter().chain(self.pending.values())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use chrono_tz::Tz;

    /// A stamp for a wall-clock time in `tz`, as the app would record it there.
    pub fn stamp_in(tz: Tz, local: &str) -> Stamp {
        let naive = chrono::NaiveDateTime::parse_from_str(local, "%Y-%m-%d %H:%M:%S").unwrap();
        let at = tz.from_local_datetime(&naive).single().unwrap();
        Stamp {
            ts: at.with_timezone(&Utc),
            date: at.date_naive(),
            tz: tz.name().to_string(),
        }
    }

    fn change(doc: &str, added: u32, removed: u32) -> Change {
        Change {
            doc: doc.into(),
            project: "p".into(),
            added,
            removed,
            source: Source::Editor,
        }
    }

    const CHI: Tz = chrono_tz::America::Chicago;

    #[test]
    fn batches_put_back_after_a_failed_write_go_out_first() {
        let t0 = Instant::now();
        let mut b = Batcher::default();
        b.add(change("d", 10, 0), stamp_in(CHI, "2026-11-27 10:00:00"), t0);
        let taken = b.due(t0 + WINDOW);
        b.put_back(taken.clone());
        // The same document can start a new batch meanwhile.
        b.add(
            change("d", 3, 0),
            stamp_in(CHI, "2026-11-27 10:02:00"),
            t0 + WINDOW,
        );
        assert_eq!(b.pending().map(|p| p.change.added).sum::<u32>(), 13);
        assert_eq!(b.due(t0 + WINDOW), taken);
        b.put_back(taken.clone());
        let all = b.drain();
        assert_eq!(
            all.iter().map(|p| p.change.added).collect::<Vec<_>>(),
            [10, 3]
        );
        assert_eq!(b.pending().count(), 0);
    }

    #[test]
    fn the_zone_label_follows_tz_when_it_names_a_zone() {
        let sys = || Some("America/Chicago".to_string());
        assert_eq!(
            zone_name(Some("Pacific/Kiritimati"), sys()),
            "Pacific/Kiritimati"
        );
        assert_eq!(zone_name(Some(":Europe/Berlin"), sys()), "Europe/Berlin");
        assert_eq!(
            zone_name(Some("/usr/share/zoneinfo/Asia/Tokyo"), sys()),
            "Asia/Tokyo"
        );
        assert_eq!(zone_name(Some("UTC"), sys()), "UTC");
        assert_eq!(
            zone_name(Some("America/Argentina/Buenos_Aires"), sys()),
            "America/Argentina/Buenos_Aires"
        );
        for odd in ["", "EST5EDT", "../etc/passwd", "Bad Zone/X"] {
            assert_eq!(zone_name(Some(odd), sys()), "America/Chicago", "{odd}");
        }
        assert_eq!(zone_name(None, sys()), "America/Chicago");
        assert_eq!(zone_name(None, None), "UTC");
    }

    #[test]
    fn saves_within_a_minute_combine() {
        let mut b = Batcher::default();
        let t0 = Instant::now();
        assert!(
            b.add(change("d", 10, 1), stamp_in(CHI, "2026-11-27 10:00:00"), t0)
                .is_none()
        );
        assert!(
            b.add(
                change("d", 5, 2),
                stamp_in(CHI, "2026-11-27 10:00:30"),
                t0 + Duration::from_secs(30)
            )
            .is_none()
        );
        assert!(b.due(t0 + Duration::from_secs(59)).is_empty());
        let out = b.due(t0 + WINDOW);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].change.added, out[0].change.removed), (15, 3));
        // The latest time is kept.
        assert_eq!(out[0].stamp, stamp_in(CHI, "2026-11-27 10:00:30"));
        assert!(b.drain().is_empty());
    }

    #[test]
    fn documents_batch_separately() {
        let mut b = Batcher::default();
        let t0 = Instant::now();
        b.add(change("a", 1, 0), stamp_in(CHI, "2026-11-27 10:00:00"), t0);
        b.add(change("b", 2, 0), stamp_in(CHI, "2026-11-27 10:00:01"), t0);
        assert_eq!(b.drain().len(), 2);
    }

    #[test]
    fn a_midnight_inside_the_window_splits_the_batch() {
        let mut b = Batcher::default();
        let t0 = Instant::now();
        b.add(change("d", 10, 0), stamp_in(CHI, "2026-11-27 23:59:40"), t0);
        let before = b
            .add(
                change("d", 7, 0),
                stamp_in(CHI, "2026-11-28 00:00:10"),
                t0 + Duration::from_secs(30),
            )
            .expect("the first batch is closed");
        assert_eq!(
            before.body(),
            Body::Words {
                date: "2026-11-27".into(),
                tz: "America/Chicago".into(),
                doc: "d".into(),
                project: "p".into(),
                added: 10,
                removed: 0,
                source: Source::Editor,
            }
        );
        let after = b.drain();
        assert_eq!(after[0].stamp.date.to_string(), "2026-11-28");
        assert_eq!(after[0].change.added, 7);
    }

    #[test]
    fn a_move_to_another_project_or_source_splits_the_batch() {
        let mut b = Batcher::default();
        let t0 = Instant::now();
        let s = stamp_in(CHI, "2026-11-27 10:00:00");
        b.add(change("d", 1, 0), s.clone(), t0);
        let moved = Change {
            project: "q".into(),
            ..change("d", 2, 0)
        };
        assert!(b.add(moved, s.clone(), t0).is_some());
        let outside = Change {
            source: Source::External,
            ..change("d", 3, 0)
        };
        assert!(b.add(outside, s, t0).is_some());
    }

    #[test]
    fn a_date_follows_the_zone_it_was_recorded_in() {
        // 22:30 in Chicago is already the next day in Berlin.
        let chi = stamp_in(CHI, "2026-11-27 22:30:00");
        assert_eq!(chi.date.to_string(), "2026-11-27");
        let ber = Stamp {
            date: chi
                .ts
                .with_timezone(&chrono_tz::Europe::Berlin)
                .date_naive(),
            ..chi.clone()
        };
        assert_eq!(ber.date.to_string(), "2026-11-28");
    }
}
