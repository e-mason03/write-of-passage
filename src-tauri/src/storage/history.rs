//! Per-document version history (Phase 3 spec §2): zstd snapshots of the
//! canonical Markdown under `.wop/history/<doc-id>/`, a JSON sidecar for each,
//! and an index table rebuilt from those files.

use super::index::Index;
use super::{parse, safe_write, wordcount};
use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const HISTORY_DIR: &str = "history";
const SNAPSHOT_EXT: &str = ".md.zst";
const SIDECAR_EXT: &str = ".json";
const ZSTD_LEVEL: i32 = 3;
/// File-name form of a snapshot time; colons aren't allowed in some file systems.
const FILE_TIME: &str = "%Y-%m-%dT%H-%M-%S%.3fZ";
/// Minimum gap between two `interval` snapshots (spec §2.2).
pub const INTERVAL: Duration = Duration::minutes(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    Interval,
    Close,
    BeforeRestore,
    BeforeReload,
    BeforeOverwrite,
    Manual,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Interval => "interval",
            Reason::Close => "close",
            Reason::BeforeRestore => "before-restore",
            Reason::BeforeReload => "before-reload",
            Reason::BeforeOverwrite => "before-overwrite",
            Reason::Manual => "manual",
        }
    }

    fn parse(s: &str) -> Reason {
        serde_json::from_value(s.into()).unwrap_or(Reason::Interval)
    }
}

/// `<timestamp>.json` next to each snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sidecar {
    pub reason: Reason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub word_count: u32,
}

/// One snapshot, as the index and the history panel see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub doc_id: String,
    /// RFC 3339, UTC, with milliseconds.
    pub taken_at: String,
    pub reason: Reason,
    pub name: Option<String>,
    pub word_count: u32,
    pub size_bytes: u64,
}

impl Entry {
    pub fn time(&self) -> Option<DateTime<Utc>> {
        DateTime::parse_from_rfc3339(&self.taken_at)
            .ok()
            .map(|t| t.with_timezone(&Utc))
    }

    /// Named snapshots are never pruned (spec §2.2).
    pub fn named(&self) -> bool {
        self.reason == Reason::Manual && self.name.as_deref().is_some_and(|n| !n.is_empty())
    }
}

pub fn root_dir(root: &Path) -> PathBuf {
    root.join(crate::library::MARKER_DIR).join(HISTORY_DIR)
}

pub fn doc_dir(root: &Path, doc_id: &str) -> PathBuf {
    root_dir(root).join(doc_id)
}

fn stamp(t: DateTime<Utc>) -> String {
    t.format(FILE_TIME).to_string()
}

fn rfc3339(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn parse_stamp(stem: &str) -> Option<DateTime<Utc>> {
    chrono::NaiveDateTime::parse_from_str(stem, FILE_TIME)
        .ok()
        .map(|t| t.and_utc())
}

fn paths(root: &Path, doc_id: &str, t: DateTime<Utc>) -> (PathBuf, PathBuf) {
    let dir = doc_dir(root, doc_id);
    let s = stamp(t);
    (
        dir.join(format!("{s}{SNAPSHOT_EXT}")),
        dir.join(format!("{s}{SIDECAR_EXT}")),
    )
}

fn entry_paths(root: &Path, e: &Entry) -> Option<(PathBuf, PathBuf)> {
    Some(paths(root, &e.doc_id, e.time()?))
}

/// Writes a snapshot and then its sidecar. Two snapshots in the same
/// millisecond get distinct times.
pub fn write(
    root: &Path,
    doc_id: &str,
    markdown: &str,
    reason: Reason,
    name: Option<String>,
    now: DateTime<Utc>,
) -> io::Result<Entry> {
    fs::create_dir_all(doc_dir(root, doc_id))?;
    let mut t = now;
    while paths(root, doc_id, t).0.exists() {
        t += Duration::milliseconds(1);
    }
    let (snap, side) = paths(root, doc_id, t);
    let compressed = zstd::encode_all(markdown.as_bytes(), ZSTD_LEVEL)?;
    safe_write(&snap, &compressed)?;
    fail::fail_point!("history::between-snapshot-and-sidecar", |_| Err(
        io::Error::other("failpoint")
    ));
    let word_count = wordcount::count_document(&parse::parse(markdown)).words;
    let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    let sidecar = Sidecar {
        reason,
        name: name.clone(),
        word_count,
    };
    let mut bytes = serde_json::to_vec(&sidecar).expect("sidecar serializes");
    bytes.push(b'\n');
    safe_write(&side, &bytes)?;
    Ok(Entry {
        doc_id: doc_id.to_string(),
        taken_at: rfc3339(t),
        reason,
        name,
        word_count,
        size_bytes: compressed.len() as u64,
    })
}

/// The Markdown of one snapshot.
pub fn read(root: &Path, e: &Entry) -> io::Result<String> {
    let (snap, _) = entry_paths(root, e).ok_or_else(|| io::Error::other("bad snapshot time"))?;
    let bytes = zstd::decode_all(fs::File::open(snap)?)?;
    String::from_utf8(bytes).map_err(io::Error::other)
}

/// Deletes a snapshot and its sidecar together.
pub fn delete(root: &Path, e: &Entry) -> io::Result<()> {
    let Some((snap, side)) = entry_paths(root, e) else {
        return Ok(());
    };
    for p in [side, snap] {
        match fs::remove_file(&p) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
    }
    Ok(())
}

/// Every snapshot of one document, read from disk, oldest first. A snapshot
/// without a sidecar (a crash between the two writes) counts as `interval`.
pub fn scan_doc(root: &Path, doc_id: &str) -> Vec<Entry> {
    let Ok(entries) = fs::read_dir(doc_dir(root, doc_id)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(stem) = name.strip_suffix(SNAPSHOT_EXT) else {
            continue;
        };
        let Some(t) = parse_stamp(stem) else { continue };
        let size_bytes = e.metadata().map(|m| m.len()).unwrap_or(0);
        let side: Option<Sidecar> =
            fs::read(doc_dir(root, doc_id).join(format!("{stem}{SIDECAR_EXT}")))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok());
        let mut entry = Entry {
            doc_id: doc_id.to_string(),
            taken_at: rfc3339(t),
            reason: Reason::Interval,
            name: None,
            word_count: 0,
            size_bytes,
        };
        match side {
            Some(s) => {
                entry.reason = s.reason;
                entry.name = s.name;
                entry.word_count = s.word_count;
            }
            None => {
                entry.word_count = read(root, &entry)
                    .map(|md| wordcount::count_document(&parse::parse(&md)).words)
                    .unwrap_or(0);
            }
        }
        out.push(entry);
    }
    out.sort_by(|a, b| a.taken_at.cmp(&b.taken_at));
    out
}

/// Every document id with a history folder.
pub fn doc_ids(root: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(root_dir(root)) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|id| super::scan::valid_id(id))
        .collect();
    ids.sort();
    ids
}

/// Deletes a document's whole history (its trash entry was purged).
pub fn remove_doc(root: &Path, doc_id: &str) -> io::Result<()> {
    match fs::remove_dir_all(doc_dir(root, doc_id)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Copies snapshots from another library's history (a backup), skipping any
/// that already exist. Returns how many were copied.
pub fn merge_from(src_root: &Path, src_id: &str, root: &Path, doc_id: &str) -> io::Result<usize> {
    let Ok(entries) = fs::read_dir(doc_dir(src_root, src_id)) else {
        return Ok(0);
    };
    let dst = doc_dir(root, doc_id);
    fs::create_dir_all(&dst)?;
    let mut copied = 0;
    for e in entries.flatten() {
        let to = dst.join(e.file_name());
        if !to.exists() && e.path().is_file() {
            fs::copy(e.path(), &to)?;
            copied += 1;
        }
    }
    Ok(copied)
}

// --- Index table ---

impl Index {
    pub fn history_list(&self, doc_id: &str) -> rusqlite::Result<Vec<Entry>> {
        let mut stmt = self.conn.prepare(
            "SELECT doc_id, taken_at, reason, name, word_count, size_bytes FROM history
             WHERE doc_id = ?1 ORDER BY taken_at DESC",
        )?;
        let rows = stmt.query_map([doc_id], row_to_entry)?;
        rows.collect()
    }

    pub fn history_latest(&self, doc_id: &str) -> rusqlite::Result<Option<Entry>> {
        self.conn
            .query_row(
                "SELECT doc_id, taken_at, reason, name, word_count, size_bytes FROM history
                 WHERE doc_id = ?1 ORDER BY taken_at DESC LIMIT 1",
                [doc_id],
                row_to_entry,
            )
            .optional()
    }

    pub fn history_all(&self) -> rusqlite::Result<Vec<Entry>> {
        let mut stmt = self.conn.prepare(
            "SELECT doc_id, taken_at, reason, name, word_count, size_bytes FROM history
             ORDER BY doc_id, taken_at",
        )?;
        let rows = stmt.query_map([], row_to_entry)?;
        rows.collect()
    }

    pub fn history_insert(&self, e: &Entry) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO history (doc_id, taken_at, reason, name, word_count, size_bytes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                e.doc_id,
                e.taken_at,
                e.reason.as_str(),
                e.name,
                e.word_count,
                e.size_bytes as i64
            ],
        )?;
        Ok(())
    }

    pub fn history_remove(&self, e: &Entry) -> rusqlite::Result<()> {
        self.conn.execute(
            "DELETE FROM history WHERE doc_id = ?1 AND taken_at = ?2",
            params![e.doc_id, e.taken_at],
        )?;
        Ok(())
    }

    /// Replaces the whole table (after reading every history folder).
    pub fn history_replace(&mut self, entries: &[Entry]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM history", [])?;
        {
            let mut insert = tx.prepare(
                "INSERT OR REPLACE INTO history (doc_id, taken_at, reason, name, word_count, size_bytes)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for e in entries {
                insert.execute(params![
                    e.doc_id,
                    e.taken_at,
                    e.reason.as_str(),
                    e.name,
                    e.word_count,
                    e.size_bytes as i64
                ])?;
            }
        }
        tx.commit()
    }
}

fn row_to_entry(r: &rusqlite::Row) -> rusqlite::Result<Entry> {
    Ok(Entry {
        doc_id: r.get(0)?,
        taken_at: r.get(1)?,
        reason: Reason::parse(&r.get::<_, String>(2)?),
        name: r.get(3)?,
        word_count: r.get(4)?,
        size_bytes: r.get::<_, i64>(5)? as u64,
    })
}

// --- Retention (spec §2.3) ---

/// Which snapshots of one document to keep. `snaps` holds each snapshot's
/// time and whether it's named; the result is parallel to it.
///
/// Hours are UTC hours, so a DST change neither merges nor splits them; days
/// are local days in `tz`. A snapshot dated after `now` (the clock went back)
/// is kept.
pub fn retain<Tz: TimeZone>(
    snaps: &[(DateTime<Utc>, bool)],
    now: DateTime<Utc>,
    tz: &Tz,
) -> Vec<bool> {
    let mut keep = vec![false; snaps.len()];
    let oldest = snaps
        .iter()
        .enumerate()
        .min_by_key(|(_, (t, _))| *t)
        .map(|(i, _)| i);
    let mut hours: HashMap<i64, usize> = HashMap::new();
    let mut days: HashMap<NaiveDate, usize> = HashMap::new();
    for (i, &(t, named)) in snaps.iter().enumerate() {
        let age = now - t;
        if named || Some(i) == oldest || age < Duration::hours(48) {
            keep[i] = true;
        } else if age < Duration::days(7) {
            newest(&mut hours, t.timestamp().div_euclid(3600), i, snaps);
        } else if age < Duration::days(30) {
            newest(&mut days, t.with_timezone(tz).date_naive(), i, snaps);
        }
    }
    for i in hours.into_values().chain(days.into_values()) {
        keep[i] = true;
    }
    keep
}

fn newest<K: std::hash::Hash + Eq>(
    buckets: &mut HashMap<K, usize>,
    key: K,
    i: usize,
    snaps: &[(DateTime<Utc>, bool)],
) {
    let slot = buckets.entry(key).or_insert(i);
    if snaps[i].0 > snaps[*slot].0 {
        *slot = i;
    }
}

/// Entries to delete from one document's history.
pub fn to_prune<Tz: TimeZone>(entries: &[Entry], now: DateTime<Utc>, tz: &Tz) -> Vec<Entry> {
    let timed: Vec<(&Entry, DateTime<Utc>)> = entries
        .iter()
        .filter_map(|e| e.time().map(|t| (e, t)))
        .collect();
    let snaps: Vec<(DateTime<Utc>, bool)> = timed.iter().map(|(e, t)| (*t, e.named())).collect();
    retain(&snaps, now, tz)
        .into_iter()
        .zip(timed)
        .filter(|(keep, _)| !keep)
        .map(|(_, (e, _))| e.clone())
        .collect()
}

/// Reads every history folder and returns the entries for the index.
pub fn scan_all(root: &Path) -> Vec<Entry> {
    doc_ids(root)
        .into_iter()
        .flat_map(|id| scan_doc(root, &id))
        .collect()
}

/// Document ids found in the `.md` files under `dir`, for purging the history
/// of a trash entry.
pub fn doc_ids_under(dir: &Path) -> HashSet<String> {
    let mut ids = HashSet::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "md")
                && let Ok(source) = fs::read_to_string(&p)
                && let Some(id) = super::frontmatter::split(&source)
                    .yaml
                    .and_then(super::frontmatter::parse)
                    .and_then(|m| m.id)
            {
                ids.insert(id);
            }
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::America::Chicago;

    const ID: &str = "7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81";

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn lib() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".wop")).unwrap();
        dir
    }

    #[test]
    fn a_snapshot_round_trips_with_its_sidecar() {
        let dir = lib();
        let e = write(
            dir.path(),
            ID,
            "Three little words\n",
            Reason::Manual,
            Some(" Before the big cut ".into()),
            t("2026-11-27T22:00:00Z"),
        )
        .unwrap();
        assert_eq!(e.taken_at, "2026-11-27T22:00:00.000Z");
        assert_eq!(e.word_count, 3);
        assert_eq!(e.name.as_deref(), Some("Before the big cut"));
        assert_eq!(read(dir.path(), &e).unwrap(), "Three little words\n");
        let side = doc_dir(dir.path(), ID).join("2026-11-27T22-00-00.000Z.json");
        let sidecar: Sidecar = serde_json::from_slice(&fs::read(side).unwrap()).unwrap();
        assert_eq!(sidecar.reason, Reason::Manual);
        assert_eq!(scan_doc(dir.path(), ID), vec![e]);
    }

    #[test]
    fn snapshots_in_the_same_millisecond_get_distinct_times() {
        let dir = lib();
        let now = t("2026-11-27T22:00:00Z");
        let a = write(dir.path(), ID, "a\n", Reason::BeforeRestore, None, now).unwrap();
        let b = write(dir.path(), ID, "b\n", Reason::Manual, None, now).unwrap();
        assert_ne!(a.taken_at, b.taken_at);
        assert_eq!(scan_doc(dir.path(), ID).len(), 2);
    }

    #[test]
    fn a_snapshot_without_a_sidecar_is_indexed_as_interval() {
        let dir = lib();
        let e = write(
            dir.path(),
            ID,
            "one two\n",
            Reason::Close,
            None,
            t("2026-11-27T22:00:00Z"),
        )
        .unwrap();
        fs::remove_file(doc_dir(dir.path(), ID).join("2026-11-27T22-00-00.000Z.json")).unwrap();
        let got = scan_doc(dir.path(), ID);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].reason, Reason::Interval);
        assert_eq!(got[0].word_count, 2);
        assert_eq!(got[0].taken_at, e.taken_at);
    }

    #[test]
    fn delete_removes_both_files() {
        let dir = lib();
        let e = write(
            dir.path(),
            ID,
            "x\n",
            Reason::Close,
            None,
            t("2026-11-27T22:00:00Z"),
        )
        .unwrap();
        delete(dir.path(), &e).unwrap();
        assert_eq!(fs::read_dir(doc_dir(dir.path(), ID)).unwrap().count(), 0);
    }

    #[test]
    fn the_index_table_round_trips_entries() {
        let dir = lib();
        let mut ix = Index::in_memory();
        let a = write(
            dir.path(),
            ID,
            "a\n",
            Reason::Interval,
            None,
            t("2026-11-27T22:00:00Z"),
        )
        .unwrap();
        let b = write(
            dir.path(),
            ID,
            "b\n",
            Reason::Manual,
            Some("n".into()),
            t("2026-11-27T23:00:00Z"),
        )
        .unwrap();
        ix.history_replace(&scan_all(dir.path())).unwrap();
        assert_eq!(ix.history_list(ID).unwrap(), vec![b.clone(), a.clone()]);
        assert_eq!(ix.history_latest(ID).unwrap(), Some(b.clone()));
        ix.history_remove(&b).unwrap();
        assert_eq!(ix.history_all().unwrap(), vec![a]);
    }

    fn kept(snaps: &[(DateTime<Utc>, bool)], now: DateTime<Utc>) -> Vec<DateTime<Utc>> {
        retain(snaps, now, &Chicago)
            .into_iter()
            .zip(snaps)
            .filter(|(k, _)| *k)
            .map(|(_, s)| s.0)
            .collect()
    }

    #[test]
    fn retention_keeps_everything_from_the_last_48_hours() {
        let now = t("2026-11-27T12:00:00Z");
        let snaps: Vec<_> = (0..(48 * 6))
            .map(|i| (now - Duration::minutes(10 * i), false))
            .collect();
        assert_eq!(kept(&snaps, now).len(), snaps.len());
    }

    #[test]
    fn retention_thins_older_snapshots_by_hour_then_day() {
        let now = t("2026-11-27T12:00:00Z");
        // Two snapshots in one hour three days ago, and two in one day ten days ago.
        let h1 = now - Duration::days(3);
        let h2 = h1 + Duration::minutes(20);
        let d1 = t("2026-11-17T15:00:00Z");
        let d2 = t("2026-11-17T20:00:00Z");
        let first = t("2026-01-01T00:00:00Z");
        let named = (t("2026-02-01T00:00:00Z"), true);
        let plain_old = (t("2026-03-01T00:00:00Z"), false);
        let snaps = [
            (first, false),
            named,
            plain_old,
            (d1, false),
            (d2, false),
            (h1, false),
            (h2, false),
        ];
        assert_eq!(kept(&snaps, now), vec![first, named.0, d2, h2]);
    }

    #[test]
    fn retention_uses_local_days_across_a_dst_change() {
        // Chicago leaves DST at 07:00 UTC on 1 November 2026. All three are the
        // same UTC day, but `a` is still 31 October locally.
        let now = t("2026-11-20T12:00:00Z");
        let a = t("2026-11-01T04:30:00Z"); // 31 Oct 23:30 CDT
        let b = t("2026-11-01T06:30:00Z"); // 1 Nov 01:30 CDT
        let c = t("2026-11-01T07:30:00Z"); // 1 Nov 01:30 CST
        let first = t("2026-10-01T00:00:00Z");
        let snaps = [(first, false), (a, false), (b, false), (c, false)];
        assert_eq!(kept(&snaps, now), vec![first, a, c]);
    }

    #[test]
    fn retention_keeps_snapshots_from_after_a_backwards_clock_jump() {
        let now = t("2026-11-27T12:00:00Z");
        let future = now + Duration::days(40);
        let snaps = [(now - Duration::days(400), false), (future, false)];
        assert_eq!(kept(&snaps, now).len(), 2);
    }

    #[test]
    fn years_of_snapshots_stay_bounded() {
        let start = t("2024-01-01T00:00:00Z");
        let mut snaps: Vec<(DateTime<Utc>, bool)> = Vec::new();
        let mut now = start;
        let mut max = 0;
        // A snapshot every 10 minutes for two years, pruning every hour.
        let mut step = 0;
        while now < start + Duration::days(730) {
            snaps.push((now, false));
            step += 1;
            if step % 6 == 0 {
                let keep = retain(&snaps, now, &Chicago);
                snaps = snaps
                    .into_iter()
                    .zip(keep)
                    .filter(|(_, k)| *k)
                    .map(|(s, _)| s)
                    .collect();
            }
            max = max.max(snaps.len());
            now += Duration::minutes(10);
        }
        // 48 h of 10-minute snapshots, 5 days of hours, about 23 days, the
        // first, and up to an hour not yet pruned.
        assert!(max <= 48 * 6 + 1 + 5 * 24 + 1 + 24 + 1 + 6, "{max}");
        assert!(snaps.contains(&(start, false)));
    }

    #[test]
    fn to_prune_never_returns_named_snapshots() {
        let now = t("2026-11-27T12:00:00Z");
        let e = |at: &str, reason, name: Option<&str>| Entry {
            doc_id: ID.into(),
            taken_at: at.into(),
            reason,
            name: name.map(Into::into),
            word_count: 1,
            size_bytes: 1,
        };
        let entries = [
            e("2025-01-01T00:00:00.000Z", Reason::Interval, None),
            e("2025-02-01T00:00:00.000Z", Reason::Manual, Some("keep")),
            e("2025-03-01T00:00:00.000Z", Reason::Manual, None),
            e("2025-04-01T00:00:00.000Z", Reason::Close, None),
        ];
        let gone: Vec<_> = to_prune(&entries, now, &Chicago)
            .into_iter()
            .map(|e| e.taken_at)
            .collect();
        assert_eq!(
            gone,
            vec!["2025-03-01T00:00:00.000Z", "2025-04-01T00:00:00.000Z"]
        );
    }

    #[test]
    fn doc_ids_under_reads_front_matter_ids() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("F")).unwrap();
        fs::write(
            dir.path().join("F/a.md"),
            format!("---\nid: {ID}\n---\n\nHi\n"),
        )
        .unwrap();
        fs::write(dir.path().join("b.md"), "No id\n").unwrap();
        assert_eq!(doc_ids_under(dir.path()), HashSet::from([ID.to_string()]));
    }
}
