mod backups;
mod config;
mod json_store;
mod paths;
mod restore;
mod savepaths;
mod steam;
#[cfg(test)]
mod test_support;

use savepaths::ManifestCache;

// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_http::init())
        .plugin(tauri_plugin_persisted_scope::init())
        .manage(ManifestCache::default())
        .invoke_handler(tauri::generate_handler![
            greet,
            paths::get_app_data_dir,
            config::get_backup_root,
            config::set_backup_root,
            steam::list_installed_games,
            savepaths::resolve_save_paths,
            savepaths::set_manual_save_path_override,
            savepaths::refresh_manifest,
            backups::create_backup,
            backups::list_backups,
            backups::rename_backup,
            backups::delete_backup,
            restore::restore_backup
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
