use super::entities::{Playlist, Track};

/// Porta: qualquer serviço de música que se consiga ler e escrever.
///
/// Implementada em `infrastructure::providers` (YouTube, Spotify, ...).
pub trait MusicProvider {
    /// Identificador do serviço, ex.: `"youtube"`.
    fn service_id(&self) -> &'static str;

    fn list_playlists(&self) -> Result<Vec<Playlist>, String>;

    fn tracks(&self, playlist_id: &str) -> Result<Vec<Track>, String>;

    fn create_playlist(&self, title: &str) -> Result<Playlist, String>;

    fn add_track(&self, playlist_id: &str, track: &Track) -> Result<(), String>;
}