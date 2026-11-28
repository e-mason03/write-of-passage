use crate::error::{AppError, AppResult, ErrorCode};
use crate::library::{self, FolderState, LibraryInfo};
use crate::logging;
use crate::settings::{Settings, SettingsStore, SettingsWarning};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::State;

pub struct AppState {
    pub settings: Mutex<SettingsStore>,
    pub warnings: Mutex<Vec<SettingsWarning>>,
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

/// Everything the first screen needs: settings, load warnings and the library, if any.
#[tauri::command]
pub fn app_startup(state: State<AppState>) -> AppResult<Startup> {
    let settings = lock(&state.settings)?.get().clone();
    let warnings = std::mem::take(&mut *lock(&state.warnings)?);
    let (library, library_error) = match &settings.library_path {
        None => (None, None),
        Some(path) => match library::open(path) {
            Ok(info) => (Some(info), None),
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
pub fn library_open(state: State<AppState>, path: PathBuf) -> AppResult<LibraryInfo> {
    let info = library::open(&path)?;
    remember(&state, &info)?;
    Ok(info)
}

#[tauri::command]
pub fn library_create(state: State<AppState>, path: PathBuf) -> AppResult<LibraryInfo> {
    let info = library::create(&path)?;
    remember(&state, &info)?;
    Ok(info)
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
