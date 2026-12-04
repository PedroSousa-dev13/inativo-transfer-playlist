use super::entities::{Playlist, Track};

/// Porta: qualquer serviço de música que se consiga ler e escrever.
///
/// Implementada em `infrastructure::providers` (YouTube, Spotify, ...).
///
/// `async fn` em trait com dispatch estático (ver `application::transfer`);
/// por isso não precisamos de `Send` no future. Não usar com `dyn`.
#[allow(async_fn_in_trait)]
pub trait MusicProvider {
    /// Identificador do serviço, ex.: `"youtube"`.
    fn service_id(&self) -> &'static str;

    async fn list_playlists(&self) -> Result<Vec<Playlist>, String>;

    async fn tracks(&self, playlist_id: &str) -> Result<Vec<Track>, String>;

    async fn create_playlist(&self, title: &str) -> Result<Playlist, String>;

    /// Procura a faixa no catálogo do serviço. `None` = não encontrada.
    async fn resolve_track(&self, track: &Track) -> Result<Option<String>, String>;

    /// Adiciona as faixas (por esta ordem), em lotes quando o serviço permitir.
    ///
    /// Devolve um resultado por faixa, na mesma ordem — uma faixa que falha
    /// não impede as restantes.
    async fn add_tracks(&self, playlist_id: &str, tracks: &[Track]) -> Vec<Result<(), String>>;
}

/// Porta: armazenamento seguro de tokens de acesso.
///
/// `Send + Sync` porque os comandos Tauri são async e atravessam threads.
///
/// Implementada em `infrastructure::token_store` (keyring do sistema).
pub trait TokenStore: Send + Sync {
    fn get(&self, service: &str, key: &str) -> Result<Option<String>, String>;

    fn set(&self, service: &str, key: &str, value: &str) -> Result<(), String>;
}