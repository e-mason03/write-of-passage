//! Tauri commands for backups, restore and secrets (Phase 3).

use crate::backup::manifest::{Kind, Manifest};
use crate::backup::restore::{self, Listed, OpenError, Opened, SnapNode};
use crate::backup::run::Outcome;
use crate::backup::service::{self, Context, LocationCheck, Scheduler, Status, Timer};
use crate::backup::{snapshot, state, systemd};
use crate::commands::{AppState, lock, start_library, stop_library};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::library::LibraryInfo;
use crate::secrets::{self, Secrets};
use crate::settings::Settings;
use crate::storage::restore::Mode;
use crate::storage::service::TreeNode;
use serde::Serialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

fn failed(message: impl Into<String>) -> AppError {
    AppError::new(ErrorCode::BackupFailed, message)
}

fn status_dir() -> AppResult<PathBuf> {
    state::default_status_dir().ok_or_else(|| failed("There's no folder for the backup status."))
}

fn secrets_err(e: secrets::Error) -> AppError {
    match e {
        secrets::Error::Locked => AppError::new(
            ErrorCode::SecretsLocked,
            "Enter the passphrase for your saved secrets first.",
        ),
        secrets::Error::WrongPassphrase => {
            AppError::new(ErrorCode::SecretsLocked, "That passphrase isn't right.")
        }
        secrets::Error::Unavailable(m) => {
            tracing::warn!(error = %m, "secret store failed");
            AppError::new(
                ErrorCode::SecretsUnavailable,
                "The secret store isn't available. See the log for details.",
            )
        }
    }
}

pub fn secrets(state: &AppState) -> AppResult<Arc<Secrets>> {
    lock(&state.secrets)?.clone().ok_or_else(|| {
        AppError::new(
            ErrorCode::SecretsUnavailable,
            "The secret store is still starting.",
        )
    })
}

/// Starts the secret store in the background: the Secret Service probe can
/// take up to 2 seconds (spec §7).
pub fn init_secrets(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let Some(file) = secrets::default_file() else {
            return;
        };
        let s = Arc::new(Secrets::init(file));
        tracing::info!(store = ?s.kind(), "secret store ready");
        if let Ok(mut slot) = app.state::<AppState>().secrets.lock() {
            *slot = Some(s);
        }
    });
}

/// The scheduler for the open library (spec §3.3).
pub fn start_scheduler(
    app: &AppHandle,
    state: &AppState,
    root: &Path,
    library_id: &str,
) -> AppResult<()> {
    let settings_app = app.clone();
    let identity_app = app.clone();
    let emitter = app.clone();
    let ctx = Context {
        root: root.to_path_buf(),
        library_id: library_id.to_string(),
        settings: Arc::new(move || {
            let st = settings_app.state::<AppState>();
            st.settings
                .lock()
                .map(|s| s.get().backup.clone())
                .unwrap_or_default()
        }),
        identity: Arc::new(move || {
            let st = identity_app.state::<AppState>();
            let s = st.secrets.lock().ok()?.clone()?;
            (!s.locked())
                .then(|| service::identity(Some(&s), None))
                .flatten()
        }),
        status_dir: status_dir()?,
        fallback_dir: state::default_fallback_dir(),
        on_run: Arc::new(move |o: &Outcome| {
            let _ = emitter.emit("backup://status", json!({ "outcome": o }));
        }),
        running: state.backup_running.clone(),
    };
    *lock(&state.scheduler)? = Some(Scheduler::start(ctx));
    Ok(())
}

fn context(app: &AppHandle, state: &AppState) -> AppResult<Context> {
    let info = lock(&state.library_info)?
        .clone()
        .ok_or_else(|| AppError::new(ErrorCode::LibraryNotOpen, "No library is open."))?;
    let settings = lock(&state.settings)?.get().backup.clone();
    let emitter = app.clone();
    // Looked up only when needed, on the backup's own thread: a keyring call
    // blocks, and may wait for an unlock prompt.
    let identity_app = app.clone();
    let identity = move || {
        let st = identity_app.state::<AppState>();
        let s = st.secrets.lock().ok()?.clone()?;
        (!s.locked())
            .then(|| service::identity(Some(&s), None))
            .flatten()
    };
    Ok(Context {
        root: info.path.clone(),
        library_id: info.library_id.to_string(),
        settings: Arc::new(move || settings.clone()),
        identity: Arc::new(identity),
        status_dir: status_dir()?,
        fallback_dir: state::default_fallback_dir(),
        on_run: Arc::new(move |o: &Outcome| {
            let _ = emitter.emit("backup://status", json!({ "outcome": o }));
        }),
        running: state.backup_running.clone(),
    })
}

fn timer(settings: &Settings) -> Timer {
    Timer {
        enabled: settings.backup.systemd_timer,
        unavailable: systemd::available().err(),
    }
}

#[tauri::command]
pub fn backup_status(state: State<AppState>) -> AppResult<Option<Status>> {
    let Some(info) = lock(&state.library_info)?.clone() else {
        return Ok(None);
    };
    let settings = lock(&state.settings)?.get().clone();
    let id = info.library_id.to_string();
    let local = state::LocalStatus::read(&status_dir()?, &id);
    let running = state
        .backup_running
        .load(std::sync::atomic::Ordering::SeqCst);
    Ok(Some(service::status(
        &settings.backup,
        &local,
        &id,
        running,
        timer(&settings),
        chrono::Utc::now(),
    )))
}

#[tauri::command]
pub fn backup_check_location(state: State<AppState>, path: PathBuf) -> AppResult<LocationCheck> {
    let root = lock(&state.library_info)?
        .as_ref()
        .map(|i| i.path.clone())
        .ok_or_else(|| AppError::new(ErrorCode::LibraryNotOpen, "No library is open."))?;
    Ok(service::check_location(&root, &path))
}

#[tauri::command]
pub fn backup_set_location(state: State<AppState>, path: Option<PathBuf>) -> AppResult<Settings> {
    if let Some(p) = &path {
        let root = lock(&state.library_info)?
            .as_ref()
            .map(|i| i.path.clone())
            .ok_or_else(|| AppError::new(ErrorCode::LibraryNotOpen, "No library is open."))?;
        let message = match service::check_location(&root, p) {
            LocationCheck::Ok { .. } => None,
            LocationCheck::InsideLibrary => {
                Some("Backups can't go inside the library they back up.")
            }
            LocationCheck::NotFolder => Some("That folder doesn't exist."),
            LocationCheck::NotWritable => Some("That folder can't be written to."),
        };
        if let Some(m) = message {
            return Err(AppError::new(ErrorCode::BackupLocationInvalid, m));
        }
    }
    lock(&state.settings)?.update(json!({ "backup": { "location": path } }))
}

/// "Back up now". Off the main thread: a backup can take a while.
#[tauri::command]
pub async fn backup_now(app: AppHandle, kind: Option<Kind>) -> AppResult<Outcome> {
    let ctx = context(&app, &app.state::<AppState>())?;
    let force = kind.or(Some(Kind::Hourly));
    tauri::async_runtime::spawn_blocking(move || {
        service::lower_priority();
        service::run_once(&ctx, force)
    })
    .await
    .map_err(|_| failed("The backup stopped unexpectedly."))
}

#[derive(Serialize)]
pub struct Summary {
    kind: Kind,
    created: String,
    documents: u32,
    words: u64,
    size: u64,
}

impl From<&Manifest> for Summary {
    fn from(m: &Manifest) -> Self {
        Summary {
            kind: m.kind,
            created: m.created.clone(),
            documents: m.documents,
            words: m.words,
            size: m.size(),
        }
    }
}

#[tauri::command]
pub async fn backup_export_zip(app: AppHandle, path: PathBuf) -> AppResult<Summary> {
    let info = lock(&app.state::<AppState>().library_info)?
        .clone()
        .ok_or_else(|| AppError::new(ErrorCode::LibraryNotOpen, "No library is open."))?;
    if path.starts_with(&info.path) {
        return Err(AppError::new(
            ErrorCode::BackupLocationInvalid,
            "Save the export outside the library.",
        ));
    }
    tauri::async_runtime::spawn_blocking(move || {
        restore::export_zip(
            &info.path,
            &info.library_id.to_string(),
            &path,
            chrono::Utc::now(),
        )
        .map(|m| Summary::from(&m))
        .map_err(|e| {
            tracing::error!(error = %e, "export failed");
            failed("The export couldn't be written. See the log for details.")
        })
    })
    .await
    .map_err(|_| failed("The export stopped unexpectedly."))?
}

#[tauri::command]
pub fn backup_list(state: State<AppState>, opened: Vec<PathBuf>) -> AppResult<Vec<Listed>> {
    let Some(info) = lock(&state.library_info)?.clone() else {
        // The first-run screen, recovering a deleted library: every library's backups.
        let settings = lock(&state.settings)?.get().backup.clone();
        let locations = [settings.location, state::default_fallback_dir()];
        let mut out = restore::list(None, None, &opened, &state::LocalStatus::default());
        for (i, loc) in locations.iter().enumerate() {
            for base in loc.as_deref().map(snapshot::bases).unwrap_or_default() {
                let (location, fallback) = if i == 0 {
                    (Some(base.as_path()), None)
                } else {
                    (None, Some(base.as_path()))
                };
                out.extend(restore::list(
                    location,
                    fallback,
                    &[],
                    &state::LocalStatus::default(),
                ));
            }
        }
        out.sort_by(|a, b| b.at.cmp(&a.at));
        return Ok(out);
    };
    let id = info.library_id.to_string();
    let settings = lock(&state.settings)?.get().backup.clone();
    let location = settings
        .location
        .as_deref()
        .map(|l| snapshot::base_dir(l, &id));
    let fallback = state::default_fallback_dir().map(|d| snapshot::base_dir(&d, &id));
    let local = state::LocalStatus::read(&status_dir()?, &id);
    Ok(restore::list(
        location.as_deref(),
        fallback.as_deref(),
        &opened,
        &local,
    ))
}

#[derive(Serialize)]
pub struct OpenedView {
    summary: Summary,
    problems: Vec<String>,
    tree: Vec<SnapNode>,
}

fn opened(state: &AppState) -> AppResult<Arc<Opened>> {
    lock(&state.opened_backup)?
        .as_ref()
        .map(|(_, o)| o.clone())
        .ok_or_else(|| failed("Choose a backup first."))
}

/// Opens a snapshot for the restore screen, unpacking archives.
#[tauri::command]
pub async fn backup_open(
    app: AppHandle,
    path: PathBuf,
    recovery_key: Option<String>,
) -> AppResult<OpenedView> {
    let scratch = status_dir()?.join("restore");
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Keyring calls block, so only on this thread, and only for an archive.
        let encrypted = path.to_string_lossy().ends_with(snapshot::ENCRYPTED_EXT);
        let identity = if !encrypted {
            None
        } else {
            let s = lock(&app2.state::<AppState>().secrets)?.clone();
            let id = service::identity(
                s.filter(|s| !s.locked()).as_deref(),
                recovery_key.as_deref(),
            );
            if recovery_key.is_some() && id.is_none() {
                return Err(AppError::new(
                    ErrorCode::BackupNeedsKey,
                    "That isn't a valid recovery key.",
                ));
            }
            id
        };
        let o = restore::open(&path, identity.as_ref(), &scratch).map_err(|e| match e {
            OpenError::NeedsKey => AppError::new(ErrorCode::BackupNeedsKey, "This backup is encrypted. Enter its recovery key."),
            OpenError::Io(e) => {
                tracing::warn!(error = %e, "couldn't open a backup");
                failed("This backup couldn't be opened. The recovery key may be wrong, or the file damaged.")
            }
        })?;
        let view = OpenedView {
            summary: Summary::from(&o.manifest),
            problems: o.problems.clone(),
            tree: restore::tree(&o.library())?,
        };
        *lock(&app2.state::<AppState>().opened_backup)? = Some((path, Arc::new(o)));
        Ok(view)
    })
    .await
    .map_err(|_| failed("Opening the backup stopped unexpectedly."))?
}

#[tauri::command]
pub fn backup_close(state: State<AppState>) -> AppResult<()> {
    *lock(&state.opened_backup)? = None;
    Ok(())
}

#[tauri::command]
pub fn backup_restore_document(
    state: State<AppState>,
    rel: String,
    mode: Mode,
) -> AppResult<TreeNode> {
    let o = opened(&state)?;
    let lib = crate::commands::library_of(&state)?;
    match mode {
        Mode::Copy => lib.restore_doc_copy(&o.library(), &rel, o.taken()),
        Mode::Replace => lib.restore_doc_replace(&o.library(), &rel, chrono::Utc::now()),
    }
}

#[tauri::command]
pub fn backup_restore_project(
    state: State<AppState>,
    rel: String,
    mode: Mode,
) -> AppResult<TreeNode> {
    let o = opened(&state)?;
    let lib = crate::commands::library_of(&state)?;
    match mode {
        Mode::Copy => lib.restore_project_copy(&o.library(), &rel, o.taken()),
        Mode::Replace => lib.restore_project_replace(&o.library(), &rel, chrono::Utc::now()),
    }
}

#[tauri::command]
pub fn backup_restore_folder(
    state: State<AppState>,
    rel: String,
    mode: Mode,
) -> AppResult<TreeNode> {
    let o = opened(&state)?;
    let lib = crate::commands::library_of(&state)?;
    match mode {
        Mode::Copy => lib.restore_folder_copy(&o.library(), &rel, o.taken()),
        Mode::Replace => lib.restore_folder_replace(&o.library(), &rel, chrono::Utc::now()),
    }
}

/// Restores the opened backup into the library folder from the first-run
/// screen, when the library is gone. It keeps the backup's library id, so
/// its backups carry on.
#[tauri::command]
pub async fn backup_restore_into(app: AppHandle) -> AppResult<LibraryInfo> {
    let state = app.state::<AppState>();
    if lock(&state.library)?.is_some() {
        return Err(failed("Close the open library first."));
    }
    let o = opened(&state)?;
    let target = lock(&state.settings)?
        .get()
        .library_path
        .clone()
        .or_else(crate::library::default_path)
        .ok_or_else(|| failed("There's no folder to restore into."))?;
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        restore::restore_into(&target, &o).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                failed(format!(
                    "{} has files in it, so nothing was restored. Move them somewhere else first.",
                    target.display()
                ))
            } else {
                tracing::error!(error = %e, "restore into a new folder failed");
                failed("The restore didn't finish. See the log for details.")
            }
        })?;
        let state = app2.state::<AppState>();
        let info = crate::library::open(&target)?;
        crate::commands::remember(&state, &info)?;
        start_library(&app2, &state, &target)?;
        Ok(info)
    })
    .await
    .map_err(|_| failed("The restore stopped unexpectedly."))?
}

/// Whole-library restore (spec §5): a fresh `pre-restore` backup first, then
/// the contents are replaced and the index rebuilt. The UI reloads after.
#[tauri::command]
pub async fn backup_restore_library(app: AppHandle) -> AppResult<LibraryInfo> {
    let state = app.state::<AppState>();
    let o = opened(&state)?;
    let info = lock(&state.library_info)?
        .clone()
        .ok_or_else(|| AppError::new(ErrorCode::LibraryNotOpen, "No library is open."))?;
    let mut ctx = context(&app, &state)?;
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let pre = service::run_once(&ctx, Some(Kind::PreRestore));
        if !matches!(pre, Outcome::Done { .. }) {
            // The location may be gone (a new machine, an unplugged drive):
            // keep the pre-restore copy on this computer instead.
            let fallback = ctx
                .fallback_dir
                .clone()
                .ok_or_else(|| failed("There's nowhere to keep a copy of the current library."))?;
            // Before any success there, a missing folder there counts as an
            // unplugged drive, so make it.
            std::fs::create_dir_all(snapshot::base_dir(&fallback, &info.library_id.to_string()))
                .map_err(|e| {
                    failed(format!(
                        "There's nowhere to keep a copy of the current library: {e}"
                    ))
                })?;
            let mut s = (ctx.settings)();
            s.location = Some(fallback);
            s.encrypt = false;
            ctx.settings = Arc::new(move || s.clone());
            let again = service::run_once(&ctx, Some(Kind::PreRestore));
            if !matches!(again, Outcome::Done { .. }) {
                tracing::error!(?pre, ?again, "pre-restore backup failed");
                return Err(failed(
                    "A copy of the current library couldn't be made, so nothing was restored.",
                ));
            }
        }
        let state = app2.state::<AppState>();
        stop_library(&state)?;
        let replaced = restore::replace_library(&info.path, &o);
        if let Err(e) = &replaced {
            tracing::error!(error = %e, "library restore failed");
        }
        // Reopen whatever is there now, so the window never sits without a library.
        let reopened = crate::library::open(&info.path)
            .and_then(|i| start_library(&app2, &state, &i.path).map(|()| i));
        replaced.map_err(|_| failed("The restore didn't finish. Your library wasn't changed."))?;
        reopened
    })
    .await
    .map_err(|_| failed("The restore stopped unexpectedly."))?
}

#[tauri::command]
pub fn backup_timer_set(state: State<AppState>, enabled: bool) -> AppResult<Settings> {
    let dir = systemd::unit_dir().ok_or_else(|| failed("There's no home folder."))?;
    if enabled {
        if let Err(why) = systemd::available() {
            return Err(failed(match why {
                systemd::Unavailable::DevProfile => "The timer is off in a development profile.",
                systemd::Unavailable::NoSystemd => "systemd isn't available on this system.",
                systemd::Unavailable::NoHome => "There's no home folder.",
            }));
        }
        let exe = systemd::exe_path()?;
        systemd::enable(&dir, &exe).map_err(|e| {
            tracing::error!(error = %e, "couldn't turn on the backup timer");
            failed("The backup timer couldn't be turned on. See the log for details.")
        })?;
    } else {
        systemd::disable(&dir).map_err(|e| {
            tracing::error!(error = %e, "couldn't turn off the backup timer");
            failed("The backup timer couldn't be turned off. See the log for details.")
        })?;
    }
    lock(&state.settings)?.update(json!({ "backup": { "systemd_timer": enabled } }))
}

/// Keeps the timer's `ExecStart` pointing at this binary (spec §6).
pub fn sync_timer(settings: &Settings) {
    if !settings.backup.systemd_timer || systemd::available().is_err() {
        return;
    }
    let (Some(dir), Ok(exe)) = (systemd::unit_dir(), systemd::exe_path()) else {
        return;
    };
    match systemd::sync_exec_start(&dir, &exe) {
        Ok(true) => tracing::info!("backup timer now points at the app's new path"),
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "couldn't update the backup timer"),
    }
}

#[derive(Serialize)]
pub struct RecoveryKey {
    /// Shown once; the user must confirm saving it.
    recovery_key: String,
    settings: Settings,
}

#[tauri::command]
pub fn backup_encryption_enable(state: State<AppState>) -> AppResult<RecoveryKey> {
    let s = secrets(&state)?;
    let (recipient, key) = service::new_identity(&s).map_err(secrets_err)?;
    let settings = lock(&state.settings)?
        .update(json!({ "backup": { "encrypt": true, "recipient": recipient } }))?;
    Ok(RecoveryKey {
        recovery_key: key.expose_str().unwrap_or_default().to_string(),
        settings,
    })
}

/// Turns encryption off. The identity stays in the store, so existing
/// encrypted snapshots can still be restored.
#[tauri::command]
pub fn backup_encryption_disable(state: State<AppState>) -> AppResult<Settings> {
    lock(&state.settings)?.update(json!({ "backup": { "encrypt": false } }))
}

#[derive(Serialize)]
pub struct SecretsStatus {
    ready: bool,
    kind: Option<secrets::Kind>,
    locked: bool,
}

#[tauri::command]
pub fn secrets_status(state: State<AppState>) -> AppResult<SecretsStatus> {
    Ok(match lock(&state.secrets)?.clone() {
        Some(s) => SecretsStatus {
            ready: true,
            kind: Some(s.kind()),
            locked: s.locked(),
        },
        None => SecretsStatus {
            ready: false,
            kind: None,
            locked: true,
        },
    })
}

#[tauri::command]
pub fn secrets_unlock(state: State<AppState>, passphrase: String) -> AppResult<()> {
    let s = secrets(&state)?;
    if s.kind() == secrets::Kind::File
        && !secrets::default_file().is_some_and(|p| p.exists())
        && !secrets::passphrase_ok(&passphrase)
    {
        return Err(AppError::new(
            ErrorCode::SecretsLocked,
            "Use a passphrase of at least 8 characters.",
        ));
    }
    s.unlock(&passphrase).map_err(secrets_err)
}
