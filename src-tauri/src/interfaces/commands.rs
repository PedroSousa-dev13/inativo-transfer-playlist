use crate::domain::entities::Playlist;
use crate::domain::ports::MusicProvider;
use crate::infrastructure::oauth::GoogleOAuth;
use crate::infrastructure::providers::youtube::{YouTubeConfig, YouTubeProvider};
use crate::infrastructure::token_store::KeyringTokenStore;

// Camada `interfaces`: comandos finos. Sem lógica de negócio aqui — ela vive em
// `application`, e a integração com cada serviço em `infrastructure`.
fn youtube_provider(store: &dyn crate::domain::ports::TokenStore) -> Result<YouTubeProvider<'_>, String> {
    let config = YouTubeConfig::from_env()?;
    Ok(YouTubeProvider::new(config, store))
}

#[tauri::command]
pub fn check_backend() -> String {
    "backend ligado (Rust + Tauri)".to_string()
}

/// Abre a janela de consentimento do YouTube numa webview e guarda os tokens.
#[tauri::command]
pub async fn youtube_sign_in(app: tauri::AppHandle) -> Result<String, String> {
    let store = KeyringTokenStore;
    let provider = youtube_provider(&store)?;

    let auth_url = provider.auth_url();
    let code = GoogleOAuth::authorize_in_webview(&app, &auth_url, provider.redirect_uri()).await?;
    provider.complete_auth(&code).await?;
    Ok("sessão iniciada no YouTube".to_string())
}

/// Lista as playlists do utilizador no YouTube.
#[tauri::command]
pub async fn youtube_playlists() -> Result<Vec<Playlist>, String> {
    let store = KeyringTokenStore;
    let provider = youtube_provider(&store)?;
    provider.list_playlists().await
}