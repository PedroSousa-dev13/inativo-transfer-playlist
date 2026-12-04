// Transfer Playlist — backend Rust/Tauri.
// Arquitetura: domain → application → infrastructure → interfaces.
// O `lib.rs` é o único ponto que conhece todas as camadas (composição).

pub mod application;
pub mod domain;
pub mod interfaces;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            interfaces::commands::check_backend
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}