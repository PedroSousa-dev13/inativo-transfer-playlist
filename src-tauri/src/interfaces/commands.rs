use crate::application::transfer::{Destination, ProgressEvent, TransferOptions, TransferPlaylist};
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

/// `true` se o serviço tem sessão válida (login feito há menos de 7 dias).
///
/// Sem `.env` não há sessão — devolve `false` em vez de erro, para a UI
/// mostrar o passo de autorização em vez de ficar sem resposta.
#[tauri::command]
pub async fn authorized(service: String) -> Result<bool, String> {
    let store = KeyringTokenStore;

    match service.as_str() {
        "youtube" => {
            let Ok(config) = YouTubeConfig::from_env() else {
                return Ok(false);
            };
            Ok(YouTubeProvider::new(config, &store).is_authorized().await)
        }
        "spotify" => {
            let Ok(config) = SpotifyConfig::from_env() else {
                return Ok(false);
            };
            Ok(SpotifyProvider::new(config, &store).is_authorized().await)
        }
        other => Err(format!("serviço desconhecido: {other}")),
    }
}

/// Abre a janela de consentimento do serviço e guarda os tokens.
///
/// O fluxo é igual para os dois serviços; só muda quem autoriza.
#[tauri::command]
pub async fn sign_in(app: tauri::AppHandle, service: String) -> Result<String, String> {
    let store = KeyringTokenStore;

    match service.as_str() {
        "youtube" => {
            let provider = YouTubeProvider::new(YouTubeConfig::from_env()?, &store);
            let auth_url = provider.auth_url();
            let code = authorize_in_webview(&app, &auth_url, provider.redirect_uri()).await?;
            provider.complete_auth(&code).await?;
            Ok("sessão iniciada no YouTube".to_string())
        }
        "spotify" => {
            let provider = SpotifyProvider::new(SpotifyConfig::from_env()?, &store);
            let auth_url = provider.auth_url();
            let code = authorize_in_webview(&app, &auth_url, provider.redirect_uri()).await?;
            provider.complete_auth(&code).await?;
            Ok("sessão iniciada no Spotify".to_string())
        }
        other => Err(format!("serviço desconhecido: {other}")),
    }
}

/// Lista as playlists do utilizador num serviço.
#[tauri::command]
pub async fn list_playlists(service: String) -> Result<Vec<Playlist>, String> {
    let store = KeyringTokenStore;

    match service.as_str() {
        "youtube" => {
            YouTubeProvider::new(YouTubeConfig::from_env()?, &store)
                .list_playlists()
                .await
        }
        "spotify" => {
            SpotifyProvider::new(SpotifyConfig::from_env()?, &store)
                .list_playlists()
                .await
        }
        other => Err(format!("serviço desconhecido: {other}")),
    }
}

/// Transfere uma playlist entre dois serviços.
///
/// `target_playlist_id` a `None` cria uma playlist nova no destino.
/// `dry_run` a `true` não escreve nada — só diz o que aconteceria.
/// O progresso vai para a UI pelo canal `on_progress`.
#[tauri::command]
pub async fn transfer_playlist(
    source: String,
    playlist_id: String,
    destination: String,
    target_playlist_id: Option<String>,
    dry_run: bool,
    on_progress: tauri::ipc::Channel<ProgressEvent>,
) -> Result<TransferResult, String> {
    let store = KeyringTokenStore;

    let target = match target_playlist_id.as_deref() {
        Some(id) if !id.is_empty() => Destination::Existing {
            playlist_id: id.to_string(),
        },
        // playlist nova fica com o nome da origem, resolvido dentro do caso de uso
        _ => Destination::New,
    };

    let options = TransferOptions { dry_run };
    let send_progress = |event: ProgressEvent| {
        let _ = on_progress.send(event);
    };

    match (source.as_str(), destination.as_str()) {
        ("youtube", "spotify") => {
            let from = YouTubeProvider::new(YouTubeConfig::from_env()?, &store);
            let to = SpotifyProvider::new(SpotifyConfig::from_env()?, &store);
            TransferPlaylist::new(&from, &to)
                .execute(&playlist_id, target, &options, Some(&send_progress))
                .await
        }
        ("spotify", "youtube") => {
            let from = SpotifyProvider::new(SpotifyConfig::from_env()?, &store);
            let to = YouTubeProvider::new(YouTubeConfig::from_env()?, &store);
            TransferPlaylist::new(&from, &to)
                .execute(&playlist_id, target, &options, Some(&send_progress))
                .await
        }
        _ => Err(format!(
            "combinação não suportada: {source} → {destination}"
        )),
    }
}
