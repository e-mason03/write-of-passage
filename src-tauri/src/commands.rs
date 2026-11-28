use crate::error::{AppError, AppResult, ErrorCode};
use crate::library::{self, FolderState, LibraryInfo};
use crate::logging;
use crate::settings::{Settings, SettingsStore, SettingsWarning};
use crate::storage::ast::{DocBody, Meta};
use crate::storage::index::{Fresh, SearchHit};
use crate::storage::service::{DocLoad, DocSaved, Library, NewDocDefaults, Rebuilt, TreeNode};
use crate::storage::watcher::{self, LibraryWatcher};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

pub struct AppState {
    pub settings: Mutex<SettingsStore>,
    pub warnings: Mutex<Vec<SettingsWarning>>,
    pub library: Mutex<Option<Arc<Library>>>,
    pub watcher: Mutex<Option<LibraryWatcher>>,
}

impl AppState {
    pub fn new(settings: SettingsStore, warnings: Vec<SettingsWarning>) -> Self {
        Self {
            settings: Mutex::new(settings),
            warnings: Mutex::new(warnings),
            library: Mutex::new(None),
            watcher: Mutex::new(None),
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

fn lock<T>(m: &Mutex<T>) -> AppResult<std::sync::MutexGuard<'_, T>> {
    m.lock()
        .map_err(|_| AppError::new(ErrorCode::Internal, "Internal state is unavailable."))
}

/// Opens the index, starts the watcher, and scans in the background so the
/// window shows before the scan finishes (spec §7.5).
fn start_library(app: &AppHandle, state: &AppState, root: &Path) -> AppResult<()> {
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
    std::thread::spawn(move || {
        let result = match lib.fresh() {
            Fresh::Existing => lib.refresh(),
            _ => lib
                .rebuild()
                .map(|r| tracing::info!(documents = r.documents, ms = r.ms, "index rebuilt")),
        };
        if let Err(e) = result {
            tracing::error!(error = %e, "library scan failed");
        }
    });
    Ok(())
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
    lock(&state.settings)?.update(patch)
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
    remember(&state, &info)?;
    start_library(&app, &state, &path)?;
    Ok(info)
}

#[tauri::command]
pub fn library_create(
    app: AppHandle,
    state: State<AppState>,
    path: PathBuf,
) -> AppResult<LibraryInfo> {
    let info = library::create(&path)?;
    remember(&state, &info)?;
    start_library(&app, &state, &path)?;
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

#[tauri::command]
pub fn doc_create(state: State<AppState>, parent_id: String, title: String) -> AppResult<TreeNode> {
    let editor = lock(&state.settings)?.get().editor.clone();
    let font = serde_json::to_value(editor.default_font)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "literata".into());
    let defaults = NewDocDefaults {
        font,
        size: u32::from(editor.default_size),
    };
    library(&state)?.doc_create(&parent_id, &title, &defaults)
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
        library(&state)?.rebuild()
    })
    .await
    .map_err(|_| AppError::new(ErrorCode::Internal, "The rebuild stopped unexpectedly."))?
}

fn remember(state: &State<AppState>, info: &LibraryInfo) -> AppResult<()> {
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
