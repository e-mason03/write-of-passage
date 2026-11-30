pub mod backup;
pub mod commands;
pub mod error;
pub mod headless;
pub mod library;
pub mod logging;
pub mod nav_guard;
pub mod secrets;
pub mod settings;
pub mod storage;
pub mod unsaved;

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
        .plugin(nav_guard::plugin())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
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
            commands::doc_markdown,
            commands::raw_to_paragraphs,
            commands::node_create,
            commands::node_rename,
            commands::node_move,
            commands::node_duplicate,
            commands::node_trash,
            commands::node_reveal,
            commands::node_set_count_doc,
            commands::trash_list,
            commands::trash_restore,
            commands::trash_delete,
            commands::trash_empty,
            commands::project_presets_get,
            commands::project_presets_set,
            commands::link_open,
            commands::unsaved_write,
            commands::unsaved_list,
            commands::unsaved_discard,
            commands::search,
            commands::index_rebuild,
            commands::history_list,
            commands::history_version,
            commands::history_take,
            commands::history_restore_as_new,
            commands::doc_plain_text,
            commands::log_frontend,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Write of Passage");
}
