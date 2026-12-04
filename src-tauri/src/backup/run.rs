//! One backup run, shared by the in-app scheduler and headless mode
//! (Phase 3 spec §3.3, §3.4, §4, §6).

use super::files;
use super::manifest::{Kind, Manifest};
use super::rotation::{self, Snap};
use super::snapshot::{self, FAILED, Plan};
use super::state::{Check, LocalStatus, LocationState, Problem};
use super::{encrypted, verify};
use crate::settings::BackupSettings;
use chrono::{DateTime, Duration, TimeZone, Utc};
use serde::Serialize;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

/// Fallback snapshots start after the location has been gone this long (spec §3.4).
pub const FALLBACK_AFTER: Duration = Duration::hours(24);
const FALLBACK_KEEP: usize = 3;
const FALLBACK_PRUNE_AFTER: Duration = Duration::days(7);
const TEST_RESTORE_EVERY: Duration = Duration::days(7);
const FAILED_KEEP: Duration = Duration::days(30);
pub const LOCK_FILE: &str = ".lock";
pub const LIBRARY_LOCK: &str = "backup.lock";
/// How long a lock is retried before the run counts as busy.
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_millis(500);
/// After a backup fails its check twice, the next scheduled try waits this long.
const RETRY_AFTER: Duration = Duration::hours(1);

/// Where a run reads and writes.
#[derive(Debug, Clone)]
pub struct Env<'a, Z: TimeZone = chrono::Local> {
    pub root: &'a Path,
    pub library_id: &'a str,
    pub settings: &'a BackupSettings,
    pub status_dir: &'a Path,
    pub fallback_dir: Option<&'a Path>,
    pub now: DateTime<Utc>,
    /// Local time, for `daily_at` and the day, week and month buckets.
    pub tz: Z,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "kebab-case")]
pub enum Outcome {
    Disabled,
    NotConfigured,
    NothingToDo,
    /// Another backup holds the lock.
    Busy,
    Unavailable {
        fallback: Option<String>,
    },
    Done {
        kind: Kind,
        snapshot: String,
        retried: bool,
    },
    Failed {
        message: String,
    },
}

impl Outcome {
    /// Exit code for headless mode: 0 unless something went wrong.
    pub fn exit_code(&self) -> i32 {
        match self {
            Outcome::Done { .. } | Outcome::NothingToDo | Outcome::Disabled => 0,
            Outcome::Busy => 0,
            Outcome::NotConfigured => 2,
            Outcome::Unavailable { .. } => 3,
            Outcome::Failed { .. } => 1,
        }
    }
}

pub fn ts(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub fn parse_ts(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

/// Which backup is due (spec §3.3): a daily one at or after `daily_at` if none
/// ran today, else an hourly one if an hour passed and the library changed.
pub fn decide<Tz: TimeZone>(
    state: &LocationState,
    s: &BackupSettings,
    fingerprint: &str,
    now: DateTime<Utc>,
    tz: &Tz,
) -> Option<Kind> {
    let last_success = state.last_success.as_deref().and_then(parse_ts);
    let failed_recently = state
        .last_failed
        .as_deref()
        .and_then(parse_ts)
        .is_some_and(|f| now - f < RETRY_AFTER && last_success.is_none_or(|s| s < f));
    if failed_recently {
        return None;
    }
    let local = now.with_timezone(tz);
    let ran_today = state
        .last_daily
        .as_deref()
        .and_then(parse_ts)
        .is_some_and(|t| t.with_timezone(tz).date_naive() == local.date_naive());
    if s.daily_time().is_some_and(|at| local.time() >= at) && !ran_today {
        return Some(Kind::Daily);
    }
    let hour_passed = state
        .last_success
        .as_deref()
        .and_then(parse_ts)
        .is_none_or(|t| now - t >= Duration::minutes(60));
    (s.hourly && hour_passed && state.fingerprint.as_deref() != Some(fingerprint))
        .then_some(Kind::Hourly)
}

/// Holds both backup locks (spec §3.3) until dropped.
pub struct Locks {
    _files: Vec<File>,
}

pub fn lock(root: &Path, base: &Path) -> io::Result<Option<Locks>> {
    let mut files = Vec::new();
    // `.wop` may have gone with an `rm -rf`; the folder still gets backed up.
    if root.is_dir() {
        fs::create_dir_all(root.join(crate::library::MARKER_DIR))?;
    }
    for p in [
        root.join(crate::library::MARKER_DIR).join(LIBRARY_LOCK),
        base.join(LOCK_FILE),
    ] {
        match lock_file(&p, LOCK_WAIT)? {
            Some(f) => files.push(f),
            None => return Ok(None),
        }
    }
    Ok(Some(Locks { _files: files }))
}

/// The library's backup lock alone, waiting up to `wait` for a running
/// backup to finish: a whole-library restore holds it while it swaps files.
pub fn lock_library(root: &Path, wait: std::time::Duration) -> io::Result<Option<File>> {
    fs::create_dir_all(root.join(crate::library::MARKER_DIR))?;
    lock_file(
        &root.join(crate::library::MARKER_DIR).join(LIBRARY_LOCK),
        wait,
    )
}

/// Held while a run reads and writes the library's local status, so
/// overlapping runs (the app, "Back up now", the timer) can't undo each other.
pub fn status_lock(dir: &Path, library_id: &str) -> io::Result<Option<File>> {
    fs::create_dir_all(dir)?;
    lock_file(
        &dir.join(format!("backup-status-{library_id}.lock")),
        LOCK_WAIT,
    )
}

/// An exclusive lock on `path`, retried until `wait` runs out. A forked
/// child can hold a copy of a just-released lock until it execs, so even a
/// short wait matters.
pub(crate) fn lock_file(path: &Path, wait: std::time::Duration) -> io::Result<Option<File>> {
    let f = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    let deadline = std::time::Instant::now() + wait;
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(Some(f)),
            Err(fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(fs::TryLockError::WouldBlock) => return Ok(None),
            Err(fs::TryLockError::Error(e)) => return Err(e),
        }
    }
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".wop-probe-{}", uuid::Uuid::new_v4().simple()));
    let ok = fs::write(&probe, b"").is_ok();
    let _ = fs::remove_file(&probe);
    ok
}

/// Runs a backup if one is due, or the `force`d kind.
pub fn run<Z: TimeZone>(env: &Env<Z>, force: Option<Kind>) -> Outcome {
    if !env.settings.enabled && force.is_none() {
        return Outcome::Disabled;
    }
    let Some(location) = env.settings.location.as_deref() else {
        return Outcome::NotConfigured;
    };
    let _status_lock = match status_lock(env.status_dir, env.library_id) {
        Ok(Some(l)) => l,
        Ok(None) => return Outcome::Busy,
        Err(e) => {
            return Outcome::Failed {
                message: e.to_string(),
            };
        }
    };
    let mut status = LocalStatus::read(env.status_dir, env.library_id);
    status.since.get_or_insert_with(|| ts(env.now));
    status.last_attempt = Some(ts(env.now));
    let base = snapshot::base_dir(location, env.library_id);
    let outcome = match run_at(env, &base, &mut status, force) {
        Ok(o) => o,
        Err(e) => {
            tracing::error!(error = %e, "backup failed");
            status.run_error = Some(Problem {
                at: ts(env.now),
                message: "The backup couldn't be written.".into(),
                details: vec![e.to_string()],
            });
            Outcome::Failed {
                message: e.to_string(),
            }
        }
    };
    if let Err(e) = status.write(env.status_dir, env.library_id) {
        tracing::warn!(error = %e, "couldn't record the backup status");
    }
    outcome
}

/// Is the configured location usable? After a success there, a missing
/// backup folder means the wrong drive (or an empty mount point), not a fresh
/// start, so nothing is written there. A newly chosen folder is fine.
fn available(location: &Path, base: &Path, status: &LocalStatus) -> bool {
    let used_before = status.success_location.as_deref() == Some(location);
    location.is_dir() && (base.is_dir() || !used_before) && writable(location)
}

fn run_at<Z: TimeZone>(
    env: &Env<Z>,
    base: &Path,
    status: &mut LocalStatus,
    force: Option<Kind>,
) -> io::Result<Outcome> {
    let location = base.parent().unwrap_or(base);
    if !available(location, base, status) {
        let since = status
            .unavailable_since
            .get_or_insert_with(|| ts(env.now))
            .clone();
        let gone = parse_ts(&since).is_some_and(|t| env.now - t > FALLBACK_AFTER);
        let fallback = if gone { fallback(env, status)? } else { None };
        tracing::info!("backup location unavailable; skipped");
        return Ok(Outcome::Unavailable { fallback });
    }
    fs::create_dir_all(base)?;
    status.unavailable_since = None;
    let Some(_locks) = lock(env.root, base)? else {
        return Ok(Outcome::Busy);
    };
    let cleaned = snapshot::clean_partials(base);
    if cleaned > 0 {
        tracing::info!(count = cleaned, "removed unfinished snapshots");
    }
    let library = files::walk(env.root)?;
    let recipient = env
        .settings
        .recipient
        .as_deref()
        .filter(|_| env.settings.encrypt);
    // Turning encryption on or off counts as a change.
    let mut fp = files::fingerprint(&library);
    if recipient.is_some() {
        fp.push_str("+age");
    }
    let mut state = LocationState::read(base);
    let kind = force.or_else(|| decide(&state, env.settings, &fp, env.now, &env.tz));
    // Nothing new to keep: the newest snapshot already holds this library.
    let current = state.fingerprint.as_deref() == Some(fp.as_str()) && has_good_snapshot(base);
    let unchanged = current && kind.is_some_and(|k| k != Kind::PreRestore);
    let Some(kind) = kind.filter(|_| !unchanged) else {
        if current {
            status.current_at = Some(ts(env.now));
        }
        if unchanged && kind == Some(Kind::Daily) {
            state.last_daily = Some(ts(env.now));
            state.write(base)?;
        }
        test_restore_if_due(env, base, &mut state, status)?;
        prune_fallback(env);
        return Ok(Outcome::NothingToDo);
    };
    let hardlinks = recipient.is_none() && snapshot::hardlinks_supported(base);
    status.hardlinks = Some(hardlinks);

    let mut retried = false;
    let mut result = attempt(env, base, kind, recipient, hardlinks);
    if let Err(problems) = &result {
        tracing::warn!(?problems, "backup failed verification; retrying once");
        retried = true;
        result = attempt(env, base, kind, recipient, hardlinks);
    }
    let outcome = match result {
        Ok((path, encrypted)) => {
            let snap = file_name(&path);
            state.last_success = Some(ts(env.now));
            match kind {
                Kind::Daily => state.last_daily = Some(ts(env.now)),
                Kind::Hourly => state.last_hourly = Some(ts(env.now)),
                _ => {}
            }
            state.fingerprint = Some(fp);
            state.last_verify = Some(Check {
                at: ts(env.now),
                snapshot: snap.clone(),
                ok: true,
                problems: Vec::new(),
            });
            status.last_success = Some(ts(env.now));
            status.success_location = Some(location.to_path_buf());
            status.last_kind = Some(kind.as_str().into());
            status.run_error = None;
            status.verify_error = None;
            if encrypted {
                status.unchecked_encrypted.push(snap.clone());
            }
            Outcome::Done {
                kind,
                snapshot: snap,
                retried,
            }
        }
        Err(problems) => {
            state.last_failed = Some(ts(env.now));
            state.last_verify = Some(Check {
                at: ts(env.now),
                snapshot: snapshot::name(env.now, kind),
                ok: false,
                problems: problems.clone(),
            });
            status.verify_error = Some(Problem {
                at: ts(env.now),
                message: "A backup failed its check twice.".into(),
                details: problems.clone(),
            });
            Outcome::Failed {
                message: problems.join("; "),
            }
        }
    };
    state.write(base)?;
    rotate(base, env.now, &env.tz)?;
    test_restore_if_due(env, base, &mut state, status)?;
    state.write(base)?;
    prune_fallback(env);
    Ok(outcome)
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn has_good_snapshot(base: &Path) -> bool {
    snapshot::list(base).iter().any(|(_, n)| !n.failed)
}

/// The newest good, unencrypted snapshot, to hard-link unchanged files from.
fn link_source(base: &Path) -> Option<(PathBuf, Manifest)> {
    snapshot::list(base)
        .into_iter()
        .rev()
        .filter(|(_, n)| !n.failed && !n.encrypted)
        .find_map(|(p, _)| Manifest::read(&p).ok().map(|m| (p, m)))
}

/// Writes and checks one snapshot. A snapshot that fails its check is renamed
/// `…_FAILED` and kept for diagnosis.
fn attempt<Z: TimeZone>(
    env: &Env<Z>,
    base: &Path,
    kind: Kind,
    recipient: Option<&str>,
    hardlinks: bool,
) -> Result<(PathBuf, bool), Vec<String>> {
    if let Some(r) = recipient {
        let path = encrypted::write(env.root, base, env.library_id, kind, env.now, r)
            .map_err(|e| vec![e.to_string()])?;
        let problems = encrypted::verify_checksum(&path);
        if problems.is_empty() {
            return Ok((path, true));
        }
        mark_failed(&path);
        return Err(problems);
    }
    let link = (kind == Kind::Hourly && hardlinks)
        .then(|| link_source(base))
        .flatten();
    let plan = Plan {
        root: env.root,
        library_id: env.library_id,
        kind,
        now: env.now,
        link_from: link.as_ref().map(|(p, m)| (p.as_path(), m)),
    };
    let (dir, _) = snapshot::write(&plan, base).map_err(|e| vec![e.to_string()])?;
    let problems = verify::verify(&dir);
    if problems.is_empty() {
        Ok((dir, false))
    } else {
        mark_failed(&dir);
        Err(problems)
    }
}

fn mark_failed(path: &Path) {
    let name = file_name(path);
    let encrypted = name.strip_suffix(snapshot::ENCRYPTED_EXT);
    let failed = match encrypted {
        Some(stem) => format!("{stem}{FAILED}{}", snapshot::ENCRYPTED_EXT),
        None => format!("{name}{FAILED}"),
    };
    if let Err(e) = fs::rename(path, path.with_file_name(&failed)) {
        tracing::warn!(error = %e, "couldn't mark a failed snapshot");
        return;
    }
    // An archive's checksum file goes with it, so removing it later finds both.
    if encrypted.is_some() {
        let sum = path.with_file_name(format!("{name}.sha256"));
        if sum.exists()
            && let Err(e) = fs::rename(&sum, path.with_file_name(format!("{failed}.sha256")))
        {
            tracing::warn!(error = %e, "couldn't rename a failed archive's checksum");
        }
    }
}

/// GFS rotation (spec §3.5). Unencrypted snapshots and encrypted archives
/// each keep their own tiers, so turning encryption on or off never prunes
/// the other kind early. Failed snapshots don't count, and go after 30 days.
pub fn rotate<Z: TimeZone>(base: &Path, now: DateTime<Utc>, tz: &Z) -> io::Result<usize> {
    let all = snapshot::list(base);
    let (good, failed): (Vec<_>, Vec<_>) = all.into_iter().partition(|(_, n)| !n.failed);
    let mut removed = 0;
    for (encrypted, tiers) in [(false, rotation::DEFAULT), (true, rotation::ENCRYPTED)] {
        let group: Vec<_> = good
            .iter()
            .filter(|(_, n)| n.encrypted == encrypted)
            .collect();
        let snaps: Vec<Snap> = group
            .iter()
            .map(|(_, n)| Snap {
                at: n.at,
                kind: n.kind,
            })
            .collect();
        let keep = rotation::keep(&snaps, now, tz, tiers);
        for ((path, _), k) in group.into_iter().zip(keep) {
            if !k {
                snapshot::remove(path)?;
                removed += 1;
            }
        }
    }
    for (path, n) in failed {
        if now - n.at > FAILED_KEEP {
            snapshot::remove(&path)?;
            removed += 1;
        }
    }
    Ok(removed)
}

fn test_restore_if_due<Z: TimeZone>(
    env: &Env<Z>,
    base: &Path,
    state: &mut LocationState,
    status: &mut LocalStatus,
) -> io::Result<()> {
    let due = state
        .last_test_restore
        .as_ref()
        .and_then(|c| parse_ts(&c.at))
        .is_none_or(|t| env.now - t >= TEST_RESTORE_EVERY);
    if !due {
        return Ok(());
    }
    let Some((dir, _)) = snapshot::list(base)
        .into_iter()
        .rev()
        .find(|(_, n)| matches!(n.kind, Kind::Hourly | Kind::Daily) && !n.failed && !n.encrypted)
    else {
        return Ok(());
    };
    let problems = verify::test_restore(&dir, base);
    let check = Check {
        at: ts(env.now),
        snapshot: file_name(&dir),
        ok: problems.is_empty(),
        problems: problems.clone(),
    };
    status.test_restore_error = (!check.ok).then(|| Problem {
        at: ts(env.now),
        message: "The weekly test restore found a problem.".into(),
        details: problems,
    });
    state.last_test_restore = Some(check);
    state.write(base)
}

/// Daily snapshots on this computer while the location is gone (spec §3.4).
/// They protect against mistakes, not disk failure.
fn fallback<Z: TimeZone>(env: &Env<Z>, status: &mut LocalStatus) -> io::Result<Option<String>> {
    let Some(dir) = env.fallback_dir else {
        return Ok(None);
    };
    let base = snapshot::base_dir(dir, env.library_id);
    fs::create_dir_all(&base)?;
    let Some(_locks) = lock(env.root, &base)? else {
        return Ok(None);
    };
    snapshot::clean_partials(&base);
    let today = env.now.with_timezone(&env.tz).date_naive();
    let existing = snapshot::list(&base);
    if existing.iter().any(|(_, n)| {
        !n.failed && n.kind != Kind::PreRestore && n.at.with_timezone(&env.tz).date_naive() == today
    }) {
        return Ok(status.fallback_last.clone());
    }
    let plan = Plan {
        root: env.root,
        library_id: env.library_id,
        kind: Kind::Daily,
        now: env.now,
        link_from: None,
    };
    let (path, _) = snapshot::write(&plan, &base)?;
    let problems = verify::verify(&path);
    if !problems.is_empty() {
        mark_failed(&path);
        status.verify_error = Some(Problem {
            at: ts(env.now),
            message: "A fallback backup failed its check.".into(),
            details: problems,
        });
        return Ok(None);
    }
    // Pre-restore copies kept here don't count: they stay for their 30 days.
    let good: Vec<_> = snapshot::list(&base)
        .into_iter()
        .filter(|(_, n)| !n.failed && n.kind != Kind::PreRestore)
        .collect();
    for (p, _) in good.iter().take(good.len().saturating_sub(FALLBACK_KEEP)) {
        snapshot::remove(p)?;
    }
    let name = file_name(&path);
    status.fallback_last = Some(ts(env.now));
    Ok(Some(name))
}

/// Once the location is back, fallback snapshots older than 7 days go.
fn prune_fallback<Z: TimeZone>(env: &Env<Z>) {
    let Some(dir) = env.fallback_dir else { return };
    let base = snapshot::base_dir(dir, env.library_id);
    for (p, n) in snapshot::list(&base) {
        let keep_for = if n.kind == Kind::PreRestore {
            Duration::days(rotation::PRE_RESTORE_DAYS)
        } else {
            FALLBACK_PRUNE_AFTER
        };
        if env.now - n.at > keep_for
            && let Err(e) = snapshot::remove(&p)
        {
            tracing::warn!(error = %e, "couldn't prune a fallback snapshot");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Europe::London;

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn settings(location: Option<&Path>) -> BackupSettings {
        BackupSettings {
            location: location.map(Path::to_path_buf),
            daily_at: "03:00".into(),
            ..Default::default()
        }
    }

    #[test]
    fn decide_prefers_a_due_daily_then_a_changed_hourly() {
        let s = settings(None);
        let mut st = LocationState::default();
        // 02:00 London: no daily yet, never backed up, so hourly.
        assert_eq!(
            decide(&st, &s, "fp", t("2026-11-28T02:00:00Z"), &London),
            Some(Kind::Hourly)
        );
        assert_eq!(
            decide(&st, &s, "fp", t("2026-11-28T03:00:00Z"), &London),
            Some(Kind::Daily)
        );
        st.last_daily = Some("2026-11-28T03:00:00Z".into());
        st.last_success = Some("2026-11-28T03:00:00Z".into());
        st.fingerprint = Some("fp".into());
        // Same fingerprint: nothing, even hours later.
        assert_eq!(
            decide(&st, &s, "fp", t("2026-11-28T09:00:00Z"), &London),
            None
        );
        // Changed, but less than an hour since the last success.
        assert_eq!(
            decide(&st, &s, "fp2", t("2026-11-28T03:30:00Z"), &London),
            None
        );
        assert_eq!(
            decide(&st, &s, "fp2", t("2026-11-28T04:00:00Z"), &London),
            Some(Kind::Hourly)
        );
        // Next day after 03:00, a daily even with no change.
        assert_eq!(
            decide(&st, &s, "fp", t("2026-11-29T03:01:00Z"), &London),
            Some(Kind::Daily)
        );
        let off = BackupSettings { hourly: false, ..s };
        assert_eq!(
            decide(&st, &off, "fp2", t("2026-11-28T09:00:00Z"), &London),
            None
        );
    }

    struct Fixture {
        lib: tempfile::TempDir,
        dest: tempfile::TempDir,
        status: tempfile::TempDir,
        fallback: tempfile::TempDir,
    }

    fn fixture() -> Fixture {
        Fixture {
            lib: snapshot::tests::library(),
            dest: tempfile::tempdir().unwrap(),
            status: tempfile::tempdir().unwrap(),
            fallback: tempfile::tempdir().unwrap(),
        }
    }

    fn env<'a>(
        f: &'a Fixture,
        s: &'a BackupSettings,
        now: DateTime<Utc>,
    ) -> Env<'a, chrono_tz::Tz> {
        Env {
            root: f.lib.path(),
            library_id: "L",
            settings: s,
            status_dir: f.status.path(),
            fallback_dir: Some(f.fallback.path()),
            now,
            tz: London,
        }
    }

    #[test]
    fn a_run_writes_verifies_records_and_then_has_nothing_to_do() {
        let f = fixture();
        let s = settings(Some(f.dest.path()));
        let now = t("2026-11-28T01:00:00Z");
        let o = run(&env(&f, &s, now), None);
        assert!(
            matches!(
                o,
                Outcome::Done {
                    kind: Kind::Hourly,
                    retried: false,
                    ..
                }
            ),
            "{o:?}"
        );
        let base = snapshot::base_dir(f.dest.path(), "L");
        let st = LocationState::read(&base);
        assert_eq!(st.last_success.as_deref(), Some("2026-11-28T01:00:00Z"));
        assert!(st.last_verify.unwrap().ok);
        let status = LocalStatus::read(f.status.path(), "L");
        assert_eq!(status.last_success.as_deref(), Some("2026-11-28T01:00:00Z"));
        // An hour later, the app open and idle: the index changes but nothing else.
        let db = crate::storage::index::path(f.lib.path());
        fs::write(db.with_extension("sqlite-wal"), b"noise").unwrap();
        let o = run(&env(&f, &s, now + Duration::hours(1)), None);
        assert_eq!(o, Outcome::NothingToDo);
    }

    #[test]
    fn deleting_a_file_triggers_the_next_hourly_backup() {
        let f = fixture();
        let s = settings(Some(f.dest.path()));
        let now = t("2026-11-28T01:00:00Z");
        run(&env(&f, &s, now), None);
        fs::remove_file(f.lib.path().join("loose.md")).unwrap();
        let o = run(&env(&f, &s, now + Duration::hours(1)), None);
        assert!(
            matches!(
                o,
                Outcome::Done {
                    kind: Kind::Hourly,
                    ..
                }
            ),
            "{o:?}"
        );
    }

    #[test]
    fn an_unchanged_library_gets_no_new_snapshot_even_when_forced_or_daily() {
        let f = fixture();
        let s = settings(Some(f.dest.path()));
        let base = snapshot::base_dir(f.dest.path(), "L");
        let now = t("2026-11-28T01:00:00Z");
        run(&env(&f, &s, now), None);
        assert_eq!(snapshot::list(&base).len(), 1);
        // "Back up now" with nothing changed.
        let o = run(&env(&f, &s, now + Duration::minutes(5)), Some(Kind::Hourly));
        assert_eq!(o, Outcome::NothingToDo);
        // The next day's daily, still unchanged.
        let next = t("2026-11-29T04:00:00Z");
        assert_eq!(run(&env(&f, &s, next), None), Outcome::NothingToDo);
        assert_eq!(snapshot::list(&base).len(), 1);
        let st = LocationState::read(&base);
        assert_eq!(st.last_daily.as_deref(), Some("2026-11-29T04:00:00Z"));
        // A change is backed up as usual.
        fs::write(f.lib.path().join("new.md"), "# New\n").unwrap();
        let o = run(
            &env(&f, &s, next + Duration::minutes(1)),
            Some(Kind::Hourly),
        );
        assert!(matches!(o, Outcome::Done { .. }), "{o:?}");
        assert_eq!(snapshot::list(&base).len(), 2);
    }

    #[test]
    fn finding_the_backup_current_is_recorded_but_pending_changes_are_not() {
        let f = fixture();
        let s = settings(Some(f.dest.path()));
        let now = t("2026-11-28T01:00:00Z");
        run(&env(&f, &s, now), None);
        // Days later, the drive back and nothing changed: current as of now.
        let later = now + Duration::hours(30);
        assert_eq!(run(&env(&f, &s, later), None), Outcome::NothingToDo);
        let status = LocalStatus::read(f.status.path(), "L");
        assert_eq!(status.current_at.as_deref(), Some("2026-11-29T07:00:00Z"));
        assert_eq!(status.last_success.as_deref(), Some("2026-11-28T01:00:00Z"));
        // A change made within the hour after a backup waits for the next
        // hourly run, and until then the backup isn't current.
        fs::write(f.lib.path().join("new.md"), "# New\n").unwrap();
        run(
            &env(&f, &s, later + Duration::minutes(1)),
            Some(Kind::Hourly),
        );
        fs::write(f.lib.path().join("newer.md"), "# Newer\n").unwrap();
        let o = run(&env(&f, &s, later + Duration::minutes(10)), None);
        assert_eq!(o, Outcome::NothingToDo);
        let status = LocalStatus::read(f.status.path(), "L");
        assert_eq!(status.current_at.as_deref(), Some("2026-11-29T07:00:00Z"));
    }

    #[test]
    fn a_pre_restore_snapshot_is_taken_even_when_unchanged() {
        let f = fixture();
        let s = settings(Some(f.dest.path()));
        let now = t("2026-11-28T01:00:00Z");
        run(&env(&f, &s, now), None);
        let o = run(
            &env(&f, &s, now + Duration::minutes(1)),
            Some(Kind::PreRestore),
        );
        assert!(
            matches!(
                o,
                Outcome::Done {
                    kind: Kind::PreRestore,
                    ..
                }
            ),
            "{o:?}"
        );
    }

    #[test]
    fn a_library_wiped_with_rm_rf_including_wop_can_still_be_backed_up() {
        let f = fixture();
        let s = settings(Some(f.dest.path()));
        let now = t("2026-11-28T01:00:00Z");
        run(&env(&f, &s, now), None);
        for e in fs::read_dir(f.lib.path()).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                fs::remove_dir_all(p)
            } else {
                fs::remove_file(p)
            }
            .unwrap();
        }
        let o = run(
            &env(&f, &s, now + Duration::minutes(1)),
            Some(Kind::PreRestore),
        );
        assert!(matches!(o, Outcome::Done { .. }), "{o:?}");
    }

    #[test]
    fn the_weekly_test_restore_uses_hourly_snapshots_too() {
        let f = fixture();
        let s = settings(Some(f.dest.path()));
        // 01:00 London: an hourly backup, and no daily yet.
        let o = run(&env(&f, &s, t("2026-11-28T01:00:00Z")), None);
        assert!(
            matches!(
                o,
                Outcome::Done {
                    kind: Kind::Hourly,
                    ..
                }
            ),
            "{o:?}"
        );
        let st = LocationState::read(&snapshot::base_dir(f.dest.path(), "L"));
        let check = st.last_test_restore.expect("a test restore ran");
        assert!(check.ok, "{check:?}");
        assert!(check.snapshot.ends_with("_hourly"));
    }

    #[test]
    fn a_failed_backup_waits_an_hour_before_trying_again() {
        let s = settings(None);
        let st = LocationState {
            last_success: Some("2026-11-28T00:00:00Z".into()),
            last_daily: Some("2026-11-28T03:00:00Z".into()),
            fingerprint: Some("old".into()),
            last_failed: Some("2026-11-28T09:00:00Z".into()),
            ..Default::default()
        };
        assert_eq!(
            decide(&st, &s, "new", t("2026-11-28T09:01:00Z"), &London),
            None
        );
        assert_eq!(
            decide(&st, &s, "new", t("2026-11-28T09:59:00Z"), &London),
            None
        );
        assert_eq!(
            decide(&st, &s, "new", t("2026-11-28T10:00:00Z"), &London),
            Some(Kind::Hourly)
        );
        // A due daily waits too.
        let next_day = t("2026-11-29T03:30:00Z");
        let failed_then = LocationState {
            last_failed: Some("2026-11-29T03:10:00Z".into()),
            ..st.clone()
        };
        assert_eq!(decide(&failed_then, &s, "new", next_day, &London), None);
    }

    #[test]
    fn a_run_while_another_holds_the_status_is_busy_and_leaves_it_alone() {
        let f = fixture();
        let s = settings(Some(f.dest.path()));
        let _held = status_lock(f.status.path(), "L").unwrap().unwrap();
        let o = run(&env(&f, &s, t("2026-11-28T01:00:00Z")), None);
        assert_eq!(o, Outcome::Busy);
        assert!(!LocalStatus::path(f.status.path(), "L").exists());
    }

    #[test]
    fn the_library_lock_waits_for_a_running_backup() {
        let f = fixture();
        let base = snapshot::base_dir(f.dest.path(), "L");
        fs::create_dir_all(&base).unwrap();
        let held = lock(f.lib.path(), &base).unwrap().unwrap();
        assert!(
            lock_library(f.lib.path(), std::time::Duration::from_millis(100))
                .unwrap()
                .is_none()
        );
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            drop(held);
        });
        assert!(
            lock_library(f.lib.path(), std::time::Duration::from_secs(5))
                .unwrap()
                .is_some()
        );
        release.join().unwrap();
    }

    #[test]
    fn a_failed_encrypted_archive_takes_its_checksum_file_along() {
        let dir = tempfile::tempdir().unwrap();
        let name = format!(
            "{}{}",
            snapshot::name(t("2026-11-28T01:00:00Z"), Kind::Hourly),
            snapshot::ENCRYPTED_EXT
        );
        let archive = dir.path().join(&name);
        fs::write(&archive, b"x").unwrap();
        fs::write(dir.path().join(format!("{name}.sha256")), b"sum").unwrap();
        mark_failed(&archive);
        let mut left: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left.len(), 2, "{left:?}");
        assert!(left.iter().all(|n| n.contains(FAILED)), "{left:?}");
        let failed = snapshot::list(dir.path()).into_iter().next().unwrap().0;
        snapshot::remove(&failed).unwrap();
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn rotation_keeps_unencrypted_snapshots_by_their_own_limits() {
        let dir = tempfile::tempdir().unwrap();
        let now = t("2026-11-28T12:00:00Z");
        // Ten months back, one unencrypted snapshot a month.
        for m in 1..=10 {
            let at = now.checked_sub_months(chrono::Months::new(m)).unwrap();
            fs::create_dir(dir.path().join(snapshot::name(at, Kind::Daily))).unwrap();
        }
        // Encryption was turned on today.
        let enc = format!(
            "{}{}",
            snapshot::name(now, Kind::Hourly),
            snapshot::ENCRYPTED_EXT
        );
        fs::write(dir.path().join(enc), b"x").unwrap();
        rotate(dir.path(), now, &London).unwrap();
        let plain = snapshot::list(dir.path())
            .into_iter()
            .filter(|(_, n)| !n.encrypted)
            .count();
        assert_eq!(plain, 10);
    }

    #[test]
    fn a_pre_restore_copy_on_this_computer_is_kept_for_30_days() {
        let f = fixture();
        let gone = f.dest.path().join("unplugged");
        let s = settings(Some(&gone));
        let start = t("2026-11-28T01:00:00Z");
        let fb = snapshot::base_dir(f.fallback.path(), "L");
        fs::create_dir_all(&fb).unwrap();
        let pre = snapshot::name(start, Kind::PreRestore);
        fs::create_dir(fb.join(&pre)).unwrap();
        run(&env(&f, &s, start), None);
        // A week of fallback dailies while the drive is away.
        for day in 1..8 {
            run(
                &env(&f, &s, start + Duration::days(day) + Duration::hours(2)),
                None,
            );
        }
        assert!(fb.join(&pre).exists(), "pushed out by the fallback dailies");
        // The drive comes back: older fallback copies go, the pre-restore stays.
        fs::create_dir_all(&gone).unwrap();
        run(&env(&f, &s, start + Duration::days(20)), None);
        assert!(fb.join(&pre).exists(), "pruned after 7 days");
        run(&env(&f, &s, start + Duration::days(31)), None);
        assert!(!fb.join(&pre).exists(), "kept past its 30 days");
    }

    #[test]
    fn a_second_run_while_the_lock_is_held_is_busy() {
        let f = fixture();
        let s = settings(Some(f.dest.path()));
        let base = snapshot::base_dir(f.dest.path(), "L");
        fs::create_dir_all(&base).unwrap();
        let _held = lock(f.lib.path(), &base).unwrap().unwrap();
        assert_eq!(
            run(&env(&f, &s, t("2026-11-28T01:00:00Z")), None),
            Outcome::Busy
        );
    }

    #[test]
    fn an_unplugged_drive_skips_then_falls_back_after_24_hours() {
        let f = fixture();
        let gone = f.dest.path().join("unplugged");
        let s = settings(Some(&gone));
        let start = t("2026-11-28T01:00:00Z");
        let o = run(&env(&f, &s, start), None);
        assert_eq!(o, Outcome::Unavailable { fallback: None });
        let o = run(&env(&f, &s, start + Duration::hours(25)), None);
        let Outcome::Unavailable {
            fallback: Some(name),
        } = o
        else {
            panic!("{o:?}");
        };
        let fb = snapshot::base_dir(f.fallback.path(), "L");
        assert!(fb.join(&name).join("manifest.json").is_file());
        // One a day, at most three kept.
        for day in 2..7 {
            run(
                &env(&f, &s, start + Duration::days(day) + Duration::hours(2)),
                None,
            );
        }
        assert_eq!(snapshot::list(&fb).len(), FALLBACK_KEEP);
        let status = LocalStatus::read(f.status.path(), "L");
        assert_eq!(
            status.unavailable_since.as_deref(),
            Some("2026-11-28T01:00:00Z")
        );
    }

    #[test]
    fn after_a_first_success_a_missing_backup_folder_counts_as_unplugged() {
        let f = fixture();
        let s = settings(Some(f.dest.path()));
        run(&env(&f, &s, t("2026-11-28T01:00:00Z")), None);
        fs::remove_dir_all(snapshot::base_dir(f.dest.path(), "L")).unwrap();
        let o = run(&env(&f, &s, t("2026-11-28T09:00:00Z")), None);
        assert!(matches!(o, Outcome::Unavailable { .. }), "{o:?}");
        assert!(!snapshot::base_dir(f.dest.path(), "L").exists());
    }

    #[test]
    fn a_new_backup_folder_is_used_even_after_successes_elsewhere() {
        let f = fixture();
        let now = t("2026-11-28T01:00:00Z");
        run(&env(&f, &settings(Some(f.dest.path())), now), None);
        let other = f.dest.path().join("USB drive");
        fs::create_dir_all(&other).unwrap();
        let o = run(
            &env(&f, &settings(Some(&other)), now + Duration::minutes(1)),
            Some(Kind::Hourly),
        );
        assert!(matches!(o, Outcome::Done { .. }), "{o:?}");
        // And once it has backups, it going missing counts as unplugged.
        fs::remove_dir_all(snapshot::base_dir(&other, "L")).unwrap();
        let o = run(
            &env(&f, &settings(Some(&other)), now + Duration::hours(2)),
            None,
        );
        assert!(matches!(o, Outcome::Unavailable { .. }), "{o:?}");
    }

    #[test]
    fn the_weekly_test_restore_runs_and_records_its_result() {
        let f = fixture();
        let s = settings(Some(f.dest.path()));
        let o = run(&env(&f, &s, t("2026-11-28T10:00:00Z")), Some(Kind::Daily));
        assert!(matches!(o, Outcome::Done { .. }));
        let st = LocationState::read(&snapshot::base_dir(f.dest.path(), "L"));
        let check = st.last_test_restore.unwrap();
        assert!(check.ok, "{check:?}");
        assert!(check.snapshot.ends_with("_daily"));
    }

    #[test]
    fn injected_corruption_is_reported_by_the_test_restore() {
        let f = fixture();
        let s = settings(Some(f.dest.path()));
        let now = t("2026-11-28T10:00:00Z");
        let Outcome::Done { snapshot: name, .. } = run(&env(&f, &s, now), Some(Kind::Daily)) else {
            panic!()
        };
        let base = snapshot::base_dir(f.dest.path(), "L");
        let doc = base.join(&name).join("library/loose.md");
        let mut b = fs::read(&doc).unwrap();
        b[0] ^= 1;
        fs::write(&doc, b).unwrap();
        // 02:00 eight days later: no backup is due, but the test restore is.
        let o = run(&env(&f, &s, t("2026-12-06T02:00:00Z")), None);
        assert_eq!(o, Outcome::NothingToDo);
        let status = LocalStatus::read(f.status.path(), "L");
        let problem = status.test_restore_error.expect("reported");
        assert!(
            problem.details.iter().any(|d| d.contains("loose.md")),
            "{problem:?}"
        );
    }

    #[test]
    fn exit_codes_follow_the_outcome() {
        assert_eq!(Outcome::NothingToDo.exit_code(), 0);
        assert_eq!(
            Outcome::Failed {
                message: String::new()
            }
            .exit_code(),
            1
        );
        assert_ne!(Outcome::NotConfigured.exit_code(), 0);
    }
}
