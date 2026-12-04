// Transfer Playlist — backend Rust/Tauri.
// Arquitetura: domain → application → infrastructure → interfaces.
// O `lib.rs` é o único ponto que conhece todas as camadas (composição).

pub mod application;
pub mod domain;
pub mod infrastructure;
pub mod interfaces;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Em desenvolvimento as configurações vêm de `.env`; em produção, do ambiente.
    // `dotenvy` não sobrescreve variáveis já definidas.
    dotenvy::dotenv().ok();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            interfaces::commands::check_backend,
            interfaces::commands::youtube_sign_in,
            interfaces::commands::youtube_playlists,
            interfaces::commands::spotify_sign_in,
            interfaces::commands::spotify_playlists,
            interfaces::commands::transfer_playlist,
            interfaces::commands::transfer_playlist_back
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}