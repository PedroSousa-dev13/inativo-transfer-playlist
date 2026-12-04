use crate::domain::entities::{Playlist, Track};
use crate::domain::ports::{MusicProvider, TokenStore};
use crate::infrastructure::oauth::{OAuthClient, OAuthConfig};

/// Configuração OAuth do YouTube, vinda de variáveis de ambiente.
///
/// `YOUTUBE_CLIENT_ID`, `YOUTUBE_CLIENT_SECRET`, `YOUTUBE_REDIRECT_URI`.
pub struct YouTubeConfig {
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
}

impl YouTubeConfig {
    pub fn from_env() -> Result<Self, String> {
        Ok(Self {
            client_id: required("YOUTUBE_CLIENT_ID")?,
            client_secret: required("YOUTUBE_CLIENT_SECRET")?,
            redirect_uri: required("YOUTUBE_REDIRECT_URI")?,
        })
    }
}

fn required(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} não está definida (ver .env.example)"))
}

/// Provider de leitura do YouTube (Fase 1: YouTube → Spotify).
///
/// Escrita (`create_playlist`/`add_track`) fica para a Fase 2, quando o
/// Spotify passar a ser a origem — por isso devolve erro explícito.
pub struct YouTubeProvider<'a> {
    oauth: OAuthClient<'a>,
}

impl<'a> YouTubeProvider<'a> {
    pub fn new(config: YouTubeConfig, store: &'a dyn TokenStore) -> Self {
        Self {
            oauth: OAuthClient::new(
                OAuthConfig {
                    service: "youtube",
                    authorize_url: "https://accounts.google.com/o/oauth2/v2/auth".to_string(),
                    token_url: "https://oauth2.googleapis.com/token".to_string(),
                    client_id: config.client_id,
                    client_secret: config.client_secret,
                    redirect_uri: config.redirect_uri,
                    scope: "https://www.googleapis.com/auth/youtube.readonly".to_string(),
                },
                store,
            ),
        }
    }

    /// URL de consentimento, para a camada `interfaces` abrir na webview.
    pub fn auth_url(&self) -> String {
        self.oauth.auth_url()
    }

    /// URI de redirect configurada (usada pela webview para saber quando terminou).
    pub fn redirect_uri(&self) -> &str {
        self.oauth.redirect_uri()
    }

    pub async fn complete_auth(&self, code: &str) -> Result<(), String> {
        self.oauth.exchange_code(code).await.map(|_| ())
    }

    /// Token pronto a usar; `None` = é preciso autorizar primeiro.
    pub async fn token(&self) -> Result<Option<String>, String> {
        self.oauth.access_token().await
    }

    async fn get_json(&self, url: &str) -> Result<serde_json::Value, String> {
        let Some(token) = self.oauth.access_token().await? else {
            return Err("sessão não iniciada no YouTube".to_string());
        };

        reqwest::Client::new()
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("pedido ao YouTube falhou: {e}"))?
            .json()
            .await
            .map_err(|e| format!("resposta do YouTube inválida: {e}"))
    }
}

fn parse_playlists(body: &serde_json::Value) -> Result<Vec<Playlist>, String> {
    let items = body
        .get("items")
        .and_then(|v| v.as_array())
        .ok_or("resposta sem items")?;

    items
        .iter()
        .map(|item| {
            let id = item
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or("resposta com playlist sem id")?;
            let title = item
                .pointer("/snippet/title")
                .and_then(|v| v.as_str())
                .unwrap_or("(sem nome)");
            Ok(Playlist {
                id: id.to_string(),
                title: title.to_string(),
            })
        })
        .collect()
}

fn parse_tracks(body: &serde_json::Value) -> Result<Vec<Track>, String> {
    let items = body
        .get("items")
        .and_then(|v| v.as_array())
        .ok_or("resposta sem items")?;

    items
        .iter()
        .filter_map(|item| {
            let id = item.pointer("/contentDetails/videoId")?.as_str()?;
            let title = item.pointer("/snippet/title")?.as_str()?;
            // o YouTube não expõe "artista" nas playlists: fica o canal
            let artist = item
                .pointer("/snippet/videoOwnerChannelTitle")
                .and_then(|v| v.as_str())
                .unwrap_or("YouTube")
                .to_string();
            Some(Ok(Track {
                id: id.to_string(),
                title: title.to_string(),
                artist,
            }))
        })
        .collect()
}

impl MusicProvider for YouTubeProvider<'_> {
    fn service_id(&self) -> &'static str {
        "youtube"
    }

    async fn list_playlists(&self) -> Result<Vec<Playlist>, String> {
        let body = self
            .get_json("https://www.googleapis.com/youtube/v3/playlists?part=snippet&mine=true")
            .await?;
        parse_playlists(&body)
    }

    async fn tracks(&self, playlist_id: &str) -> Result<Vec<Track>, String> {
        let body = self
            .get_json(&format!(
                "https://www.googleapis.com/youtube/v3/playlistItems?part=snippet,contentDetails&maxResults=50&playlistId={playlist_id}"
            ))
            .await?;
        parse_tracks(&body)
    }

    async fn create_playlist(&self, _title: &str) -> Result<Playlist, String> {
        // shortcut: escrita no YouTube fica para a Fase 2 (Spotify → YouTube)
        Err("escrita no YouTube ainda não implementada (Fase 2)".to_string())
    }

    async fn add_track(&self, _playlist_id: &str, _track: &Track) -> Result<(), String> {
        Err("escrita no YouTube ainda não implementada (Fase 2)".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_playlists_da_resposta() {
        let body: serde_json::Value = serde_json::from_str(
            r#"{"items":[
                {"id":"PL123","snippet":{"title":"Metal"}},
                {"id":"PL456","snippet":{"title":"Jazz"}}
            ]}"#,
        )
        .unwrap();

        let playlists = parse_playlists(&body).unwrap();

        assert_eq!(
            playlists,
            vec![
                Playlist {
                    id: "PL123".into(),
                    title: "Metal".into()
                },
                Playlist {
                    id: "PL456".into(),
                    title: "Jazz".into()
                },
            ]
        );
    }

    #[test]
    fn le_faixas_e_usa_o_canal_como_artista() {
        let body: serde_json::Value = serde_json::from_str(
            r#"{"items":[
                {"snippet":{
                    "title":"Master of Puppets",
                    "videoOwnerChannelTitle":"Metallica",
                    "publishedAt":"2020-01-01T00:00:00Z"
                },
                "contentDetails":{"videoId":"dQw4w9WgXcQ","videoPublishedAt":"2009-10-25T00:00:00Z"}}
            ]}"#,
        )
        .unwrap();

        let tracks = parse_tracks(&body).unwrap();

        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].id, "dQw4w9WgXcQ");
        assert_eq!(tracks[0].title, "Master of Puppets");
        assert_eq!(tracks[0].artist, "Metallica");
    }

    #[test]
    fn resposta_sem_items_devolve_erro() {
        let body: serde_json::Value = serde_json::from_str(r#"{"error":"nope"}"#).unwrap();

        assert!(parse_playlists(&body).is_err());
        assert!(parse_tracks(&body).is_err());
    }
}