use crate::backup::restore::Opened;
use crate::backup::service::Scheduler;
use crate::error::{AppError, AppResult, ErrorCode};
use crate::library::{self, FolderState, LibraryInfo};
use crate::logging;
use crate::secrets::Secrets;
use crate::settings::{HeaderPresets, Settings, SettingsStore, SettingsWarning};
use crate::storage::ast::{DocBody, Document, Meta};
use crate::storage::history;
use crate::storage::index::{Fresh, Kind, SearchHit};
use crate::storage::service::{DocLoad, DocSaved, Library, NewDocDefaults, Rebuilt, TreeNode};
use crate::storage::tree::{Renamed, TRASH_MAX_AGE, TrashItem};
use crate::storage::versions::{Listed, Version};
use crate::storage::watcher::{self, LibraryWatcher};
use crate::unsaved;
use serde::Serialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

pub struct AppState {
    pub settings: Mutex<SettingsStore>,
    pub warnings: Mutex<Vec<SettingsWarning>>,
    pub library: Mutex<Option<Arc<Library>>>,
    pub library_info: Mutex<Option<LibraryInfo>>,
    pub watcher: Mutex<Option<LibraryWatcher>>,
    pub scheduler: Mutex<Option<Scheduler>>,
    pub backup_running: Arc<AtomicBool>,
    /// The snapshot the restore screen has open.
    pub opened_backup: Mutex<Option<(PathBuf, Arc<Opened>)>>,
    pub secrets: Mutex<Option<Arc<Secrets>>>,
    pub goals: Mutex<Option<Arc<crate::goals::service::Goals>>>,
    /// The open library's `.wop/app.lock`, held while it's open (Phase 4 §7).
    pub app_lock: Mutex<Option<(PathBuf, std::fs::File)>>,
}

impl AppState {
    pub fn new(settings: SettingsStore, warnings: Vec<SettingsWarning>) -> Self {
        Self {
            settings: Mutex::new(settings),
            warnings: Mutex::new(warnings),
            library: Mutex::new(None),
            library_info: Mutex::new(None),
            watcher: Mutex::new(None),
            scheduler: Mutex::new(None),
            backup_running: Arc::new(AtomicBool::new(false)),
            opened_backup: Mutex::new(None),
            secrets: Mutex::new(None),
            goals: Mutex::new(None),
            app_lock: Mutex::new(None),
        }
    }
}

#[derive(Serialize)]
pub struct Startup {
    settings: Settings,
    warnings: Vec<SettingsWarning>,
    library: Option<LibraryInfo>,
    library_error: Option<AppError>,
    default_library_path: Option<PathBuf>,
}

pub fn lock<T>(m: &Mutex<T>) -> AppResult<std::sync::MutexGuard<'_, T>> {
    m.lock()
        .map_err(|_| AppError::new(ErrorCode::Internal, "Internal state is unavailable."))
}

/// Opens the index, starts the watcher, and scans in the background so the
/// window shows before the scan finishes (spec §7.5).
pub fn start_library(app: &AppHandle, state: &AppState, root: &Path) -> AppResult<()> {
    let info = library::open(root)?;
    take_app_lock(state, root)?;
    crate::goals_commands::stop(state)?;
    let device_id = lock(&state.settings)?.get().device_id.to_string();
    let emitter = app.clone();
    let lib = Library::open(
        root,
        &device_id,
        Arc::new(move |event| {
            if let Err(e) = emitter.emit(event.name(), event.payload()) {
                tracing::warn!(error = %e, "couldn't send a library event");
            }
        }),
    )?;
    *lock(&state.watcher)? = None;
    match watcher::start(lib.clone(), watcher::Mode::Native) {
        Ok(w) => *lock(&state.watcher)? = Some(w),
        Err(e) => tracing::warn!(error = %e, "file watcher unavailable"),
    }
    *lock(&state.library)? = Some(lib.clone());
    let goals = match crate::goals_commands::start(app, state, root, &lib) {
        Ok(g) => Some(g),
        Err(e) => {
            tracing::warn!(error = %e, "goals unavailable");
            None
        }
    };
    *lock(&state.scheduler)? = None;
    if let Err(e) =
        crate::backup_commands::start_scheduler(app, state, root, &info.library_id.to_string())
    {
        tracing::warn!(error = %e, "backup scheduler unavailable");
    }
    *lock(&state.library_info)? = Some(info);
    let weak = Arc::downgrade(&lib);
    std::thread::spawn(move || {
        let result = match lib.fresh() {
            Fresh::Existing => lib
                .refresh()
                .and_then(|()| lib.history_sync(chrono::Utc::now()).map(drop)),
            _ => lib
                .rebuild()
                .map(|r| tracing::info!(documents = r.documents, ms = r.ms, "index rebuilt")),
        };
        if let Err(e) = result {
            tracing::error!(error = %e, "library scan failed");
        }
        if let Some(g) = goals
            && let Err(e) = g.catch_up()
        {
            tracing::error!(error = %e, "reading the goal logs failed");
        }
        drop(lib);
        purge_daily(weak);
    });
    Ok(())
}

/// Closes the library: no watcher, scheduler or open snapshot (before a
/// whole-library restore).
pub fn stop_library(state: &AppState) -> AppResult<()> {
    *lock(&state.scheduler)? = None;
    *lock(&state.watcher)? = None;
    crate::goals_commands::stop(state)?;
    *lock(&state.library)? = None;
    *lock(&state.library_info)? = None;
    *lock(&state.app_lock)? = None;
    Ok(())
}

/// Locks the library against a second running copy. Reopening the library
/// already open keeps its lock; a different one takes over from the old.
fn take_app_lock(state: &AppState, root: &Path) -> AppResult<()> {
    let same = |a: &Path| {
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        canon(a) == canon(root)
    };
    let mut held = lock(&state.app_lock)?;
    if held.as_ref().is_some_and(|(p, _)| same(p)) {
        return Ok(());
    }
    // A copy that's just closing may still hold it for a moment.
    let file = library::lock(root, std::time::Duration::from_secs(3))?;
    *held = Some((root.to_path_buf(), file));
    Ok(())
}

/// Empties old trash entries now and every 24 hours while the library is open (Phase 2 §4.3).
fn purge_daily(lib: std::sync::Weak<Library>) {
    const DAY: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
    while let Some(lib) = lib.upgrade() {
        match lib.trash_purge(chrono::Utc::now(), TRASH_MAX_AGE) {
            Ok(0) => {}
            Ok(n) => tracing::info!(count = n, "purged old trash entries"),
            Err(e) => tracing::warn!(error = %e, "trash purge failed"),
        }
        drop(lib);
        std::thread::sleep(DAY);
    }
}

pub fn library_of(state: &AppState) -> AppResult<Arc<Library>> {
    lock(&state.library)?
        .clone()
        .ok_or_else(|| AppError::new(ErrorCode::LibraryNotOpen, "No library is open."))
}

fn library(state: &State<AppState>) -> AppResult<Arc<Library>> {
    lock(&state.library)?
        .clone()
        .ok_or_else(|| AppError::new(ErrorCode::LibraryNotOpen, "No library is open."))
}

/// Everything the first screen needs: settings, load warnings and the library, if any.
#[tauri::command]
pub fn app_startup(app: AppHandle, state: State<AppState>) -> AppResult<Startup> {
    let settings = lock(&state.settings)?.get().clone();
    let warnings = std::mem::take(&mut *lock(&state.warnings)?);
    let (library, library_error) = match &settings.library_path {
        None => (None, None),
        Some(path) => match library::open(path) {
            Ok(info) => match start_library(&app, &state, path) {
                Ok(()) => (Some(info), None),
                Err(e) => (None, Some(e)),
            },
            Err(e) => (None, Some(e)),
        },
    };
    Ok(Startup {
        settings,
        warnings,
        library,
        library_error,
        default_library_path: library::default_path(),
    })
}

#[tauri::command]
pub fn settings_get(state: State<AppState>) -> AppResult<Settings> {
    Ok(lock(&state.settings)?.get().clone())
}

#[tauri::command]
pub fn settings_update(state: State<AppState>, patch: Value) -> AppResult<Settings> {
    let settings = lock(&state.settings)?.update(patch)?;
    crate::goals_commands::settings_changed(&state, &settings);
    Ok(settings)
}

#[tauri::command]
pub fn library_inspect(path: PathBuf) -> AppResult<FolderState> {
    library::inspect(&path)
}

#[tauri::command]
pub fn library_open(
    app: AppHandle,
    state: State<AppState>,
    path: PathBuf,
) -> AppResult<LibraryInfo> {
    let info = library::open(&path)?;
    // Only once it's open: a library open in another window is refused here.
    start_library(&app, &state, &path)?;
    remember(&state, &info)?;
    Ok(info)
}

#[tauri::command]
pub fn library_create(
    app: AppHandle,
    state: State<AppState>,
    path: PathBuf,
) -> AppResult<LibraryInfo> {
    let info = library::create(&path)?;
    // Only once it's open: a library open in another window is refused here.
    start_library(&app, &state, &path)?;
    remember(&state, &info)?;
    Ok(info)
}

#[tauri::command]
pub fn library_tree(state: State<AppState>) -> AppResult<Vec<TreeNode>> {
    library(&state)?.tree()
}

#[tauri::command]
pub fn doc_load(state: State<AppState>, id: String) -> AppResult<DocLoad> {
    library(&state)?.doc_load(&id)
}

#[tauri::command]
pub fn doc_save(
    state: State<AppState>,
    id: String,
    meta: Meta,
    ast: DocBody,
    base_hash: String,
    dirty: bool,
) -> AppResult<DocSaved> {
    library(&state)?.doc_save(&id, meta, ast, &base_hash, dirty)
}

fn doc_defaults(state: &State<AppState>) -> AppResult<NewDocDefaults> {
    let editor = lock(&state.settings)?.get().editor.clone();
    let font = serde_json::to_value(editor.default_font)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "literata".into());
    Ok(NewDocDefaults {
        font,
        size: u32::from(editor.default_size),
    })
}

#[tauri::command]
pub fn doc_create(state: State<AppState>, parent_id: String, title: String) -> AppResult<TreeNode> {
    let defaults = doc_defaults(&state)?;
    library(&state)?.doc_create(&parent_id, &title, &defaults)
}

/// Canonical Markdown for an editor document, for the conflict diff (Phase 2 §2.6).
#[tauri::command]
pub fn doc_markdown(meta: Meta, ast: DocBody) -> String {
    crate::storage::serialize::serialize(&Document {
        meta,
        blocks: ast.blocks,
        footnotes: ast.footnotes,
    })
}

#[tauri::command]
pub fn raw_to_paragraphs(text: String) -> Vec<String> {
    crate::storage::raw_text::raw_to_paragraphs(&text)
}

#[tauri::command]
pub fn node_create(
    state: State<AppState>,
    parent_id: Option<String>,
    kind: Kind,
    name: String,
) -> AppResult<TreeNode> {
    let defaults = doc_defaults(&state)?;
    library(&state)?.node_create(parent_id.as_deref(), kind, &name, &defaults)
}

#[tauri::command]
pub fn node_rename(state: State<AppState>, id: String, name: String) -> AppResult<Renamed> {
    library(&state)?.node_rename(&id, &name)
}

#[tauri::command]
pub fn node_move(
    state: State<AppState>,
    id: String,
    new_parent_id: String,
    index: usize,
) -> AppResult<()> {
    library(&state)?.node_move(&id, &new_parent_id, index)
}

#[tauri::command]
pub fn node_duplicate(state: State<AppState>, id: String) -> AppResult<TreeNode> {
    library(&state)?.node_duplicate(&id)
}

#[tauri::command]
pub fn node_trash(state: State<AppState>, id: String) -> AppResult<()> {
    library(&state)?.node_trash(&id, chrono::Utc::now())
}

#[tauri::command]
pub fn trash_list(state: State<AppState>) -> AppResult<Vec<TrashItem>> {
    library(&state)?.trash_list()
}

#[tauri::command]
pub fn trash_restore(state: State<AppState>, id: String) -> AppResult<TreeNode> {
    library(&state)?.trash_restore(&id)
}

#[tauri::command]
pub fn trash_delete(state: State<AppState>, id: String) -> AppResult<()> {
    library(&state)?.trash_delete(&id)
}

#[tauri::command]
pub fn trash_empty(state: State<AppState>) -> AppResult<usize> {
    library(&state)?.trash_empty()
}

#[tauri::command]
pub fn node_set_count_doc(
    state: State<AppState>,
    container_id: String,
    doc_id: Option<String>,
) -> AppResult<()> {
    library(&state)?.set_count_doc(&container_id, doc_id.as_deref())
}

#[tauri::command]
pub fn project_presets_get(
    state: State<AppState>,
    project_id: String,
) -> AppResult<Option<HeaderPresets>> {
    library(&state)?.project_presets(&project_id)
}

#[tauri::command]
pub fn project_presets_set(
    state: State<AppState>,
    project_id: String,
    presets: Option<HeaderPresets>,
) -> AppResult<()> {
    library(&state)?.set_project_presets(&project_id, presets)
}

#[tauri::command]
pub fn history_list(state: State<AppState>, doc_id: String) -> AppResult<Vec<Listed>> {
    library(&state)?.history_listed(&doc_id)
}

#[tauri::command]
pub fn history_version(
    state: State<AppState>,
    doc_id: String,
    taken_at: String,
) -> AppResult<Version> {
    library(&state)?.history_version(&doc_id, &taken_at)
}

/// Takes a snapshot of the file, or of `meta` and `ast` when the editor's
/// version is the one about to be lost.
#[tauri::command]
pub fn history_take(
    state: State<AppState>,
    doc_id: String,
    reason: history::Reason,
    name: Option<String>,
    meta: Option<Meta>,
    ast: Option<DocBody>,
) -> AppResult<Option<history::Entry>> {
    let content = meta.zip(ast);
    library(&state)?.history_take(&doc_id, reason, name, content, chrono::Utc::now())
}

#[tauri::command]
pub fn history_restore_as_new(
    state: State<AppState>,
    doc_id: String,
    taken_at: String,
) -> AppResult<TreeNode> {
    library(&state)?.history_restore_as_new(&doc_id, &taken_at)
}

/// Plain text of editor content, for the history panel's word diff.
#[tauri::command]
pub fn doc_plain_text(meta: Meta, ast: DocBody) -> String {
    crate::storage::versions::plain_text(meta, ast)
}

/// End-to-end tests set this to a file that records what would have been opened.
const OPENER_LOG: &str = "WOP_E2E_OPENER_LOG";

pub(crate) fn log_open(what: &str) -> bool {
    let Some(path) = std::env::var_os(OPENER_LOG).filter(|p| !p.is_empty()) else {
        return false;
    };
    use std::io::Write;
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| writeln!(f, "{what}"));
    if let Err(e) = written {
        tracing::warn!(error = %e, "couldn't write the opener log");
    }
    true
}

/// Opens a link in the system browser or mail client, after checking its scheme again.
#[tauri::command]
pub fn link_open(app: AppHandle, url: String) -> AppResult<()> {
    if !crate::storage::href::is_valid(&url) {
        return Err(AppError::new(
            ErrorCode::LinkInvalid,
            "Only web (https://) and email links can be opened.",
        ));
    }
    if log_open(&format!("open {url}")) {
        return Ok(());
    }
    app.opener().open_url(&url, None::<&str>).map_err(|e| {
        tracing::warn!(error = %e, "couldn't open a link");
        AppError::new(ErrorCode::Io, "The link couldn't be opened.")
    })
}

/// "Reveal in file manager", falling back to opening the parent folder.
#[tauri::command]
pub fn node_reveal(app: AppHandle, state: State<AppState>, id: String) -> AppResult<()> {
    let path = library(&state)?.node_path(&id)?;
    if log_open(&format!("reveal {}", path.display())) {
        return Ok(());
    }
    if let Err(e) = app.opener().reveal_item_in_dir(&path) {
        tracing::info!(error = %e, "reveal failed; opening the folder instead");
        let dir = path.parent().unwrap_or(&path);
        std::process::Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map_err(AppError::from)?;
    }
    Ok(())
}

fn unsaved_dir() -> AppResult<PathBuf> {
    unsaved::default_dir()
        .ok_or_else(|| AppError::new(ErrorCode::Io, "There's no folder for unsaved changes."))
}

#[tauri::command]
pub fn unsaved_write(id: String, content: Value) -> AppResult<()> {
    unsaved::write(&unsaved_dir()?, &id, &content)
}

#[tauri::command]
pub fn unsaved_list() -> AppResult<Vec<Value>> {
    Ok(unsaved::list(&unsaved_dir()?))
}

#[tauri::command]
pub fn unsaved_discard(id: String) -> AppResult<()> {
    unsaved::discard(&unsaved_dir()?, &id)
}

#[tauri::command]
pub fn search(state: State<AppState>, query: String, limit: u32) -> AppResult<Vec<SearchHit>> {
    library(&state)?.search(&query, limit)
}

#[tauri::command]
pub async fn index_rebuild(app: AppHandle) -> AppResult<Rebuilt> {
    // Off the main thread: a rebuild can take a few seconds.
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let rebuilt = library(&state)?.rebuild()?;
        let goals = lock(&state.goals)?.clone();
        if let Some(g) = goals {
            g.rebuild()?;
        }
        Ok(rebuilt)
    })
    .await
    .map_err(|_| AppError::new(ErrorCode::Internal, "The rebuild stopped unexpectedly."))?
}

pub fn remember(state: &AppState, info: &LibraryInfo) -> AppResult<()> {
    lock(&state.settings)?.update(json!({ "library_path": info.path }))?;
    tracing::info!(library_id = %info.library_id, "library opened");
    Ok(())
}

#[tauri::command]
pub fn log_frontend(level: String, message: String) {
    let message = logging::clip(&message);
    match level.as_str() {
        "error" => tracing::error!(target: "frontend", "{message}"),
        "warn" => tracing::warn!(target: "frontend", "{message}"),
        _ => tracing::info!(target: "frontend", "{message}"),
    }
}
