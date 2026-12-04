use crate::application::transfer::{Destination, ProgressEvent, TransferOptions, TransferPlaylist};
use crate::domain::entities::{Playlist, TransferResult};
use crate::domain::ports::{MusicProvider, TokenStore};
use crate::infrastructure::oauth::authorize_in_browser;
use crate::infrastructure::providers::spotify::{
    SpotifyConfig, SpotifyProvider, redirect_uri as spotify_redirect_uri,
};
use crate::infrastructure::providers::youtube::{
    YouTubeConfig, YouTubeProvider, redirect_uri as youtube_redirect_uri,
};
use crate::infrastructure::token_store::KeyringTokenStore;

// Camada `interfaces`: comandos finos. Sem lógica de negócio aqui — ela vive em
// `application`, e a integração com cada serviço em `infrastructure`.

/// Prefixo estável para o frontend distinguir "falta configurar" de outros erros.
fn config_missing(service: &str, error: String) -> String {
    format!("CONFIG_MISSING:{service}:{error}")
}

fn youtube_config(store: &dyn TokenStore) -> Result<YouTubeConfig, String> {
    YouTubeConfig::load(store).map_err(|error| config_missing("youtube", error))
}

fn spotify_config(store: &dyn TokenStore) -> Result<SpotifyConfig, String> {
    SpotifyConfig::load(store).map_err(|error| config_missing("spotify", error))
}

#[tauri::command]
pub fn check_backend() -> String {
    "backend ligado (Rust + Tauri)".to_string()
}

/// Estado da configuração de um serviço (Client ID/Secret já definidos?).
#[derive(serde::Serialize)]
pub struct ConfigStatus {
    pub configured: bool,
    pub redirect_uri: String,
}

/// Indica se o serviço já tem credenciais e qual o redirect a registar na consola.
#[tauri::command]
pub fn config_status(service: String) -> Result<ConfigStatus, String> {
    let store = KeyringTokenStore;

    match service.as_str() {
        "youtube" => Ok(ConfigStatus {
            configured: YouTubeConfig::load(&store).is_ok(),
            redirect_uri: youtube_redirect_uri(&store),
        }),
        "spotify" => Ok(ConfigStatus {
            configured: SpotifyConfig::load(&store).is_ok(),
            redirect_uri: spotify_redirect_uri(&store),
        }),
        other => Err(format!("serviço desconhecido: {other}")),
    }
}

/// Guarda as credenciais OAuth no keyring do sistema (nunca no projeto).
///
/// Credenciais novas invalidam a sessão antiga: o utilizador volta a autorizar.
#[tauri::command]
pub fn save_config(
    service: String,
    client_id: String,
    client_secret: String,
) -> Result<(), String> {
    if !matches!(service.as_str(), "youtube" | "spotify") {
        return Err(format!("serviço desconhecido: {service}"));
    }

    let client_id = client_id.trim();
    let client_secret = client_secret.trim();
    if client_id.is_empty() || client_secret.is_empty() {
        return Err("preenche o Client ID e o Client Secret".to_string());
    }

    let store = KeyringTokenStore;
    store.set(&service, "client_id", client_id)?;
    store.set(&service, "client_secret", client_secret)?;
    for key in [
        "access_token",
        "refresh_token",
        "expires_at",
        "authorized_at",
    ] {
        store.remove(&service, key)?;
    }
    Ok(())
}

/// `true` se o serviço tem sessão válida (login feito há menos de 7 dias).
///
/// Sem configuração não há sessão — devolve `false` em vez de erro, para a UI
/// mostrar o passo de configuração em vez de ficar sem resposta.
#[tauri::command]
pub async fn authorized(service: String) -> Result<bool, String> {
    let store = KeyringTokenStore;

    match service.as_str() {
        "youtube" => {
            let Ok(config) = YouTubeConfig::load(&store) else {
                return Ok(false);
            };
            Ok(YouTubeProvider::new(config, &store).is_authorized().await)
        }
        "spotify" => {
            let Ok(config) = SpotifyConfig::load(&store) else {
                return Ok(false);
            };
            Ok(SpotifyProvider::new(config, &store).is_authorized().await)
        }
        other => Err(format!("serviço desconhecido: {other}")),
    }
}

/// Abre a autorização no browser do sistema e guarda os tokens.
///
/// O fluxo é igual para os dois serviços; só muda quem autoriza.
#[tauri::command]
pub async fn sign_in(app: tauri::AppHandle, service: String) -> Result<String, String> {
    let store = KeyringTokenStore;

    match service.as_str() {
        "youtube" => {
            let provider = YouTubeProvider::new(youtube_config(&store)?, &store);
            let auth_url = provider.auth_url();
            let code = authorize_in_browser(&app, &auth_url, provider.redirect_uri()).await?;
            provider.complete_auth(&code).await?;
            Ok("sessão iniciada no YouTube".to_string())
        }
        "spotify" => {
            let provider = SpotifyProvider::new(spotify_config(&store)?, &store);
            let auth_url = provider.auth_url();
            let code = authorize_in_browser(&app, &auth_url, provider.redirect_uri()).await?;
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
            YouTubeProvider::new(youtube_config(&store)?, &store)
                .list_playlists()
                .await
        }
        "spotify" => {
            SpotifyProvider::new(spotify_config(&store)?, &store)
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
            let from = YouTubeProvider::new(youtube_config(&store)?, &store);
            let to = SpotifyProvider::new(spotify_config(&store)?, &store);
            TransferPlaylist::new(&from, &to)
                .execute(&playlist_id, target, &options, Some(&send_progress))
                .await
        }
        ("spotify", "youtube") => {
            let from = SpotifyProvider::new(spotify_config(&store)?, &store);
            let to = YouTubeProvider::new(youtube_config(&store)?, &store);
            TransferPlaylist::new(&from, &to)
                .execute(&playlist_id, target, &options, Some(&send_progress))
                .await
        }
        _ => Err(format!(
            "combinação não suportada: {source} → {destination}"
        )),
    }
}
