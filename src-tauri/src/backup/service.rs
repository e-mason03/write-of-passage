//! What the app needs around backup runs: the status the UI shows, checking
//! a chosen location, the encryption keys and the scheduler thread
//! (Phase 3 spec §3.1, §3.3, §4, §8).

use super::manifest::Kind;
use super::run::{self, Env, Outcome, parse_ts};
use super::snapshot;
use super::state::{Check, LocalStatus, LocationState, Problem};
use super::systemd;
use crate::secrets::{self, Secret, Secrets};
use crate::settings::BackupSettings;
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub const OVERDUE_AMBER: Duration = Duration::hours(24);
pub const OVERDUE_RED: Duration = Duration::hours(72);
/// Catch-up waits this long after launch, so it doesn't compete with startup.
pub const FIRST_TICK: std::time::Duration = std::time::Duration::from_secs(120);
pub const TICK: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Overdue {
    None,
    Amber,
    Red,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Timer {
    pub enabled: bool,
    pub unavailable: Option<systemd::Unavailable>,
}

/// Everything the status bar and Settings → Backups show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Status {
    pub enabled: bool,
    pub location: Option<PathBuf>,
    pub running: bool,
    pub last_success: Option<String>,
    pub current_at: Option<String>,
    pub overdue: Overdue,
    pub unavailable_since: Option<String>,
    pub fallback_last: Option<String>,
    pub hardlinks: Option<bool>,
    pub problems: Vec<Problem>,
    pub last_verify: Option<Check>,
    pub last_test_restore: Option<Check>,
    pub encrypt: bool,
    pub timer: Timer,
    /// Bytes the snapshots in the location take, roughly.
    pub disk_use: Option<u64>,
    pub snapshots: usize,
}

/// From the last success, or a later run that found the backup current;
/// before any success, from the first attempt.
pub fn overdue(local: &LocalStatus, now: DateTime<Utc>) -> Overdue {
    let backed_up = [&local.last_success, &local.current_at]
        .into_iter()
        .filter_map(|t| t.as_deref().and_then(parse_ts))
        .max();
    let Some(from) = backed_up.or_else(|| local.since.as_deref().and_then(parse_ts)) else {
        return Overdue::None;
    };
    let age = now - from;
    if age > OVERDUE_RED {
        Overdue::Red
    } else if age > OVERDUE_AMBER {
        Overdue::Amber
    } else {
        Overdue::None
    }
}

/// Disk use of the snapshots in `base`. Hard-linked files count once.
fn disk_use(base: &Path) -> u64 {
    let mut seen = std::collections::HashSet::new();
    let mut total = 0;
    let mut stack = vec![base.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                stack.push(e.path());
            } else if seen.insert((m.dev(), m.ino())) {
                total += m.len();
            }
        }
    }
    total
}

pub fn status(
    settings: &BackupSettings,
    local: &LocalStatus,
    library_id: &str,
    running: bool,
    timer: Timer,
    now: DateTime<Utc>,
) -> Status {
    let base = settings
        .location
        .as_deref()
        .map(|l| snapshot::base_dir(l, library_id))
        .filter(|b| b.is_dir());
    let state = base.as_deref().map(LocationState::read);
    let problems = [
        &local.run_error,
        &local.verify_error,
        &local.test_restore_error,
    ]
    .into_iter()
    .flatten()
    .cloned()
    .collect();
    Status {
        enabled: settings.enabled,
        location: settings.location.clone(),
        running,
        last_success: local.last_success.clone(),
        current_at: local.current_at.clone(),
        overdue: if settings.location.is_some() && settings.enabled {
            overdue(local, now)
        } else {
            Overdue::None
        },
        unavailable_since: local.unavailable_since.clone(),
        fallback_last: local.fallback_last.clone(),
        hardlinks: local.hardlinks,
        problems,
        last_verify: state.as_ref().and_then(|s| s.last_verify.clone()),
        last_test_restore: state.as_ref().and_then(|s| s.last_test_restore.clone()),
        encrypt: settings.encrypt,
        timer,
        disk_use: base.as_deref().map(disk_use),
        snapshots: base.as_deref().map_or(0, |b| snapshot::list(b).len()),
    }
}

/// What's wrong with a chosen backup folder, if anything (spec §3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "result", rename_all = "kebab-case")]
pub enum LocationCheck {
    /// Usable. `same_disk` gets a warning: it won't survive the disk failing.
    Ok {
        same_disk: bool,
        hardlinks: bool,
    },
    InsideLibrary,
    NotFolder,
    NotWritable,
}

pub fn check_location(library: &Path, location: &Path) -> LocationCheck {
    let Ok(loc) = location.canonicalize() else {
        return LocationCheck::NotFolder;
    };
    if !loc.is_dir() {
        return LocationCheck::NotFolder;
    }
    let lib = library
        .canonicalize()
        .unwrap_or_else(|_| library.to_path_buf());
    if loc.starts_with(&lib) {
        return LocationCheck::InsideLibrary;
    }
    let probe = loc.join(format!(".wop-probe-{}", uuid::Uuid::new_v4().simple()));
    if std::fs::write(&probe, b"").is_err() {
        return LocationCheck::NotWritable;
    }
    let _ = std::fs::remove_file(&probe);
    let dev = |p: &Path| std::fs::metadata(p).map(|m| m.dev()).ok();
    LocationCheck::Ok {
        same_disk: dev(&loc).is_some() && dev(&loc) == dev(&lib),
        hardlinks: snapshot::hardlinks_supported(&loc),
    }
}

/// Turning encryption on (spec §8): a new X25519 identity goes into the
/// secret store, and its public key is returned for `backup.recipient`. The
/// caller shows the identity once as the recovery key.
pub fn new_identity(secrets: &Secrets) -> secrets::Result<(String, Secret)> {
    use age::secrecy::ExposeSecret;
    let id = age::x25519::Identity::generate();
    let key = Secret::from_text(id.to_string().expose_secret());
    secrets.set(secrets::BACKUP_IDENTITY, &key)?;
    Ok((id.to_public().to_string(), key))
}

/// The identity for turning encryption on: the stored one if there is one,
/// so archives made before encryption was last turned off still open with
/// it, otherwise a new one. Returns its public key and the identity itself,
/// which the UI shows as the recovery key.
pub fn encryption_identity(secrets: &Secrets) -> secrets::Result<(String, Secret)> {
    if let Some(key) = secrets.get(secrets::BACKUP_IDENTITY)?
        && let Some(id) = key
            .expose_str()
            .and_then(|k| k.parse::<age::x25519::Identity>().ok())
    {
        return Ok((id.to_public().to_string(), key));
    }
    new_identity(secrets)
}

/// The backup identity, from the secret store or a typed recovery key.
pub fn identity(
    secrets: Option<&Secrets>,
    recovery_key: Option<&str>,
) -> Option<age::x25519::Identity> {
    if let Some(k) = recovery_key {
        return k.trim().parse().ok();
    }
    let s = secrets?.get(secrets::BACKUP_IDENTITY).ok()??;
    s.expose_str()?.parse().ok()
}

/// The full check of encrypted snapshots that so far passed only their
/// checksum, now that the identity is available (spec §8).
pub fn check_encrypted(
    base: &Path,
    local: &mut LocalStatus,
    identity: &age::x25519::Identity,
    now: DateTime<Utc>,
) {
    let pending = std::mem::take(&mut local.unchecked_encrypted);
    for name in pending {
        let path = base.join(&name);
        if !path.exists() {
            continue;
        }
        let problems = super::encrypted::full_verify(&path, identity, base);
        if !problems.is_empty() {
            local.verify_error = Some(Problem {
                at: run::ts(now),
                message: "An encrypted backup failed its full check.".into(),
                details: problems,
            });
        }
    }
}

/// Lowers the calling thread's priority, so backups never slow typing.
pub fn lower_priority() {
    // SAFETY: setpriority on the calling thread's own id has no memory effects.
    unsafe {
        let tid = libc::gettid();
        libc::setpriority(libc::PRIO_PROCESS, tid as libc::id_t, 10);
    }
}

/// What the scheduler reads each tick.
pub struct Context {
    pub root: PathBuf,
    pub library_id: String,
    pub settings: Arc<dyn Fn() -> BackupSettings + Send + Sync>,
    pub identity: Arc<dyn Fn() -> Option<age::x25519::Identity> + Send + Sync>,
    pub status_dir: PathBuf,
    pub fallback_dir: Option<PathBuf>,
    pub on_run: Arc<dyn Fn(&Outcome) + Send + Sync>,
    pub running: Arc<AtomicBool>,
}

/// The `pre-restore` snapshot before a whole-library restore (spec §5). If
/// the backup location is gone (a new machine, an unplugged drive), the copy
/// is kept on this computer instead, recorded in a throwaway status so the
/// location's own record (where backups went, since when it's been missing)
/// stays as it was.
pub fn pre_restore(ctx: &Context) -> Result<(), String> {
    let pre = run_once(ctx, Some(Kind::PreRestore));
    if matches!(pre, Outcome::Done { .. }) {
        return Ok(());
    }
    let nowhere = "There's nowhere to keep a copy of the current library.";
    let fallback = ctx.fallback_dir.clone().ok_or(nowhere)?;
    std::fs::create_dir_all(&fallback).map_err(|e| format!("{nowhere} {e}"))?;
    let scratch = tempfile::tempdir().map_err(|e| format!("{nowhere} {e}"))?;
    let mut s = (ctx.settings)();
    s.location = Some(fallback);
    s.encrypt = false;
    let here = Context {
        root: ctx.root.clone(),
        library_id: ctx.library_id.clone(),
        settings: Arc::new(move || s.clone()),
        identity: ctx.identity.clone(),
        status_dir: scratch.path().to_path_buf(),
        fallback_dir: None,
        on_run: Arc::new(|_| {}),
        running: ctx.running.clone(),
    };
    let again = run_once(&here, Some(Kind::PreRestore));
    if matches!(again, Outcome::Done { .. }) {
        Ok(())
    } else {
        tracing::error!(?pre, ?again, "pre-restore backup failed");
        Err("A copy of the current library couldn't be made, so nothing was restored.".into())
    }
}

/// Runs a backup now, on the calling thread.
pub fn run_once(ctx: &Context, force: Option<Kind>) -> Outcome {
    let settings = (ctx.settings)();
    ctx.running.store(true, Ordering::SeqCst);
    let env = Env {
        root: &ctx.root,
        library_id: &ctx.library_id,
        settings: &settings,
        status_dir: &ctx.status_dir,
        fallback_dir: ctx.fallback_dir.as_deref(),
        now: Utc::now(),
        tz: chrono::Local,
    };
    let outcome = run::run(&env, force);
    let status_lock = run::status_lock(&ctx.status_dir, &ctx.library_id)
        .ok()
        .flatten();
    let mut local = LocalStatus::read(&ctx.status_dir, &ctx.library_id);
    if status_lock.is_some()
        && !local.unchecked_encrypted.is_empty()
        && let (Some(loc), Some(id)) = (settings.location.as_deref(), (ctx.identity)())
    {
        check_encrypted(
            &snapshot::base_dir(loc, &ctx.library_id),
            &mut local,
            &id,
            Utc::now(),
        );
        let _ = local.write(&ctx.status_dir, &ctx.library_id);
    }
    ctx.running.store(false, Ordering::SeqCst);
    (ctx.on_run)(&outcome);
    outcome
}

/// The scheduler: wakes every minute and runs whatever is due (spec §3.3).
/// It stops when `stop` is set, checked every second.
pub struct Scheduler {
    stop: Arc<AtomicBool>,
}

impl Scheduler {
    pub fn start(ctx: Context) -> Scheduler {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::Builder::new()
            .name("backup".into())
            .spawn(move || {
                lower_priority();
                let mut wait = FIRST_TICK;
                loop {
                    let deadline = std::time::Instant::now() + wait;
                    while std::time::Instant::now() < deadline {
                        if flag.load(Ordering::SeqCst) {
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_secs(1));
                    }
                    let outcome = run_once(&ctx, None);
                    if !matches!(
                        outcome,
                        Outcome::NothingToDo | Outcome::NotConfigured | Outcome::Disabled
                    ) {
                        tracing::info!(?outcome, "scheduled backup");
                    }
                    wait = TICK;
                }
            })
            .expect("can start the backup thread");
        Scheduler { stop }
    }
}

impl Drop for Scheduler {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn overdue_turns_amber_after_a_day_and_red_after_three() {
        let mut l = LocalStatus {
            last_success: Some("2026-11-27T10:00:00Z".into()),
            ..Default::default()
        };
        assert_eq!(overdue(&l, t("2026-11-28T09:00:00Z")), Overdue::None);
        assert_eq!(overdue(&l, t("2026-11-28T11:00:00Z")), Overdue::Amber);
        assert_eq!(overdue(&l, t("2026-11-30T11:00:00Z")), Overdue::Red);
        l.last_success = None;
        assert_eq!(overdue(&l, t("2026-11-30T11:00:00Z")), Overdue::None);
        l.since = Some("2026-11-27T10:00:00Z".into());
        assert_eq!(overdue(&l, t("2026-11-28T11:00:00Z")), Overdue::Amber);
    }

    #[test]
    fn a_backup_confirmed_current_isnt_overdue() {
        let l = LocalStatus {
            last_success: Some("2026-11-27T10:00:00Z".into()),
            current_at: Some("2026-11-30T10:00:00Z".into()),
            ..Default::default()
        };
        assert_eq!(overdue(&l, t("2026-11-30T11:00:00Z")), Overdue::None);
        assert_eq!(overdue(&l, t("2026-12-01T11:00:00Z")), Overdue::Amber);
    }

    #[test]
    fn turning_encryption_back_on_keeps_the_existing_key() {
        let dir = tempfile::tempdir().unwrap();
        let s = Secrets::file(dir.path().join("secrets.age"));
        s.unlock("correct horse").unwrap();
        let (first, key) = encryption_identity(&s).unwrap();
        let (again, same) = encryption_identity(&s).unwrap();
        assert_eq!(first, again);
        assert_eq!(key.expose_str(), same.expose_str());
        assert!(first.starts_with("age1"));
    }

    fn context(lib: &Path, location: &Path, status: &Path, fallback: &Path) -> Context {
        let s = BackupSettings {
            location: Some(location.to_path_buf()),
            daily_at: "03:00".into(),
            ..Default::default()
        };
        Context {
            root: lib.to_path_buf(),
            library_id: "L".into(),
            settings: Arc::new(move || s.clone()),
            identity: Arc::new(|| None),
            status_dir: status.to_path_buf(),
            fallback_dir: Some(fallback.to_path_buf()),
            on_run: Arc::new(|_| {}),
            running: Arc::new(AtomicBool::new(false)),
        }
    }

    #[test]
    fn a_pre_restore_copy_kept_here_doesnt_count_as_a_backup_at_the_drive() {
        let lib = snapshot::tests::library();
        let drive = tempfile::tempdir().unwrap();
        let status = tempfile::tempdir().unwrap();
        let fallback = tempfile::tempdir().unwrap();
        let ctx = context(lib.path(), drive.path(), status.path(), fallback.path());
        assert!(matches!(
            run_once(&ctx, Some(Kind::Hourly)),
            Outcome::Done { .. }
        ));
        let before = LocalStatus::read(status.path(), "L");
        // The drive is unplugged: its folder is an empty mount point.
        std::fs::remove_dir_all(snapshot::base_dir(drive.path(), "L")).unwrap();
        pre_restore(&ctx).unwrap();
        let kept = snapshot::list(&snapshot::base_dir(fallback.path(), "L"));
        assert!(
            kept.iter().any(|(_, n)| n.kind == Kind::PreRestore),
            "{kept:?}"
        );
        let after = LocalStatus::read(status.path(), "L");
        assert_eq!(after.success_location, before.success_location);
        assert_eq!(after.last_success, before.last_success);
        assert!(after.unavailable_since.is_some());
        // So the next run still treats the empty mount point as the wrong drive.
        assert!(matches!(
            run_once(&ctx, Some(Kind::Hourly)),
            Outcome::Unavailable { .. }
        ));
        assert!(!snapshot::base_dir(drive.path(), "L").exists());
    }

    #[test]
    fn a_location_must_be_outside_the_library_and_writable() {
        let lib = tempfile::tempdir().unwrap();
        let inside = lib.path().join("Backups");
        std::fs::create_dir(&inside).unwrap();
        assert_eq!(
            check_location(lib.path(), &inside),
            LocationCheck::InsideLibrary
        );
        assert_eq!(
            check_location(lib.path(), lib.path()),
            LocationCheck::InsideLibrary
        );
        assert_eq!(
            check_location(lib.path(), &lib.path().join("nope")),
            LocationCheck::NotFolder
        );
        let other = tempfile::tempdir().unwrap();
        let LocationCheck::Ok { same_disk, .. } = check_location(lib.path(), other.path()) else {
            panic!()
        };
        // Both temp folders are on the same disk.
        assert!(same_disk);
    }

    #[test]
    fn status_reports_problems_until_they_clear() {
        let local = LocalStatus {
            last_success: Some("2026-11-27T10:00:00Z".into()),
            verify_error: Some(Problem {
                at: "2026-11-27T10:00:00Z".into(),
                message: "A backup failed its check twice.".into(),
                details: vec!["checksum mismatch: library/a.md".into()],
            }),
            ..Default::default()
        };
        let s = BackupSettings {
            location: Some("/nowhere".into()),
            ..Default::default()
        };
        let timer = Timer {
            enabled: false,
            unavailable: None,
        };
        let st = status(&s, &local, "L", false, timer, t("2026-11-30T12:00:00Z"));
        assert_eq!(st.problems.len(), 1);
        assert_eq!(st.overdue, Overdue::Red);
        assert_eq!(st.snapshots, 0);
    }

    #[test]
    fn a_new_identity_is_stored_and_its_recovery_key_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let secrets = Secrets::file(dir.path().join("s.age"));
        secrets.unlock("a long passphrase").unwrap();
        let (recipient, key) = new_identity(&secrets).unwrap();
        assert!(recipient.starts_with("age1"));
        let from_store = identity(Some(&secrets), None).unwrap();
        assert_eq!(from_store.to_public().to_string(), recipient);
        let typed = identity(None, key.expose_str()).unwrap();
        assert_eq!(typed.to_public().to_string(), recipient);
        assert!(identity(None, Some("not a key")).is_none());
    }
}
