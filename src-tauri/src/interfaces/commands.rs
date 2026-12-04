use crate::application::transfer::TransferPlaylist;
use crate::domain::entities::{Playlist, TransferResult};
use crate::domain::ports::MusicProvider;
use crate::infrastructure::oauth::authorize_in_webview;
use crate::infrastructure::providers::spotify::{SpotifyConfig, SpotifyProvider};
use crate::infrastructure::providers::youtube::{YouTubeConfig, YouTubeProvider};
use crate::infrastructure::token_store::KeyringTokenStore;

// Camada `interfaces`: comandos finos. Sem lógica de negócio aqui — ela vive em
// `application`, e a integração com cada serviço em `infrastructure`.

#[tauri::command]
pub fn check_backend() -> String {
    "backend ligado (Rust + Tauri)".to_string()
}

/// Abre a janela de consentimento do YouTube numa webview e guarda os tokens.
#[tauri::command]
pub async fn youtube_sign_in(app: tauri::AppHandle) -> Result<String, String> {
    let store = KeyringTokenStore;
    let provider = YouTubeProvider::new(YouTubeConfig::from_env()?, &store);

    let auth_url = provider.auth_url();
    let code = authorize_in_webview(&app, &auth_url, provider.redirect_uri()).await?;
    provider.complete_auth(&code).await?;
    Ok("sessão iniciada no YouTube".to_string())
}

/// Lista as playlists do utilizador no YouTube.
#[tauri::command]
pub async fn youtube_playlists() -> Result<Vec<Playlist>, String> {
    let store = KeyringTokenStore;
    let provider = YouTubeProvider::new(YouTubeConfig::from_env()?, &store);
    provider.list_playlists().await
}

/// Lista as playlists do utilizador no Spotify.
#[tauri::command]
pub async fn spotify_playlists() -> Result<Vec<Playlist>, String> {
    let store = KeyringTokenStore;
    let provider = SpotifyProvider::new(SpotifyConfig::from_env()?, &store);
    provider.list_playlists().await
}

/// Abre a janela de consentimento do Spotify e guarda os tokens.
#[tauri::command]
pub async fn spotify_sign_in(app: tauri::AppHandle) -> Result<String, String> {
    let store = KeyringTokenStore;
    let provider = SpotifyProvider::new(SpotifyConfig::from_env()?, &store);

    let auth_url = provider.auth_url();
    let code = authorize_in_webview(&app, &auth_url, provider.redirect_uri()).await?;
    provider.complete_auth(&code).await?;
    Ok("sessão iniciada no Spotify".to_string())
}

/// Transfere uma playlist do YouTube para o Spotify.
///
/// A orquestração vive no caso de uso (`application`); aqui só ligamos os dois
/// providers concretos, ambos a ler do mesmo `TokenStore`.
#[tauri::command]
pub async fn transfer_playlist(playlist_id: String) -> Result<TransferResult, String> {
    let store = KeyringTokenStore;
    let source = YouTubeProvider::new(YouTubeConfig::from_env()?, &store);
    let destination = SpotifyProvider::new(SpotifyConfig::from_env()?, &store);

    TransferPlaylist::new(&source, &destination)
        .execute(&playlist_id)
        .await
}

/// Transfere uma playlist do Spotify para o YouTube (mesmo caso de uso, invertido).
#[tauri::command]
pub async fn transfer_playlist_back(playlist_id: String) -> Result<TransferResult, String> {
    let store = KeyringTokenStore;
    let source = SpotifyProvider::new(SpotifyConfig::from_env()?, &store);
    let destination = YouTubeProvider::new(YouTubeConfig::from_env()?, &store);

    TransferPlaylist::new(&source, &destination)
        .execute(&playlist_id)
        .await
}