pub mod commands;
pub mod error;
pub mod library;
pub mod logging;
pub mod settings;
pub mod storage;

use commands::AppState;
use settings::SettingsStore;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _log_guard = logging::default_dir().and_then(|dir| match logging::init(&dir) {
        Ok(guard) => Some(guard),
        Err(e) => {
            eprintln!("logging unavailable: {e}");
            None
        }
    });
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting");

    let settings_path = settings::default_path().expect("no config directory (is HOME set?)");
    let (store, warnings) =
        SettingsStore::load_or_init(settings_path).expect("settings folder isn't writable");

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .manage(AppState::new(store, warnings))
        .invoke_handler(tauri::generate_handler![
            commands::app_startup,
            commands::settings_get,
            commands::settings_update,
            commands::library_inspect,
            commands::library_open,
            commands::library_create,
            commands::library_tree,
            commands::doc_load,
            commands::doc_save,
            commands::doc_create,
            commands::search,
            commands::index_rebuild,
            commands::log_frontend,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Write of Passage");
}
