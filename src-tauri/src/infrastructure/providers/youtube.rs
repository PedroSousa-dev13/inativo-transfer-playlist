use crate::domain::entities::{Playlist, Track};
use crate::domain::ports::{MusicProvider, TokenStore};
use crate::infrastructure::oauth::{OAuthClient, OAuthConfig};
use crate::infrastructure::providers::{SearchHit, pick_best, setting};

/// Configuração OAuth do YouTube.
///
/// Lida do keyring (definida na própria app) ou, em desenvolvimento, de
/// `YOUTUBE_CLIENT_ID`, `YOUTUBE_CLIENT_SECRET` e `YOUTUBE_REDIRECT_URI`.
pub struct YouTubeConfig {
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
}

/// URI que tem de estar registado na consola do Google.
pub const DEFAULT_REDIRECT_URI: &str = "http://127.0.0.1:8914/callback";

impl YouTubeConfig {
    pub fn load(store: &dyn TokenStore) -> Result<Self, String> {
        Ok(Self {
            client_id: setting(store, "youtube", "client_id", "YOUTUBE_CLIENT_ID")
                .ok_or("Client ID do YouTube em falta")?,
            client_secret: setting(store, "youtube", "client_secret", "YOUTUBE_CLIENT_SECRET")
                .ok_or("Client Secret do YouTube em falta")?,
            redirect_uri: redirect_uri(store),
        })
    }
}

/// Redirect efetivo: o guardado na app, o do `.env` ou o padrão.
pub fn redirect_uri(store: &dyn TokenStore) -> String {
    setting(store, "youtube", "redirect_uri", "YOUTUBE_REDIRECT_URI")
        .unwrap_or_else(|| DEFAULT_REDIRECT_URI.to_string())
}

/// Limite de páginas lidas por playlist (o YouTube paginada a 50).
const MAX_PAGES: usize = 20;

/// YouTube serve de origem (leitura) e de destino (escrita).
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
                    // `force-ssl` cobre leitura e escrita de playlists.
                    // shortcut: mudar de escopos obriga o utilizador a
                    // reautorizar a app (novo consentimento).
                    scope: "https://www.googleapis.com/auth/youtube.force-ssl".to_string(),
                    // sem isto o Google não devolve refresh token
                    extra_auth_params: &[("access_type", "offline")],
                },
                store,
            ),
        }
    }

    pub fn auth_url(&self) -> String {
        self.oauth.auth_url()
    }

    pub fn redirect_uri(&self) -> &str {
        self.oauth.redirect_uri()
    }

    pub async fn complete_auth(&self, code: &str) -> Result<(), String> {
        self.oauth.exchange_code(code).await.map(|_| ())
    }

    pub async fn is_authorized(&self) -> bool {
        self.oauth.authorized().await
    }

    /// URL de consentimento, para a camada `interfaces` abrir na webview.
    async fn token(&self) -> Result<String, String> {
        self.oauth
            .access_token()
            .await?
            .ok_or_else(|| "sessão não iniciada no YouTube".to_string())
    }

    async fn get(&self, url: &str) -> Result<serde_json::Value, String> {
        reqwest::Client::new()
            .get(url)
            .bearer_auth(self.token().await?)
            .send()
            .await
            .map_err(|e| format!("pedido ao YouTube falhou: {e}"))?
            .json()
            .await
            .map_err(|e| format!("resposta do YouTube inválida: {e}"))
    }

    async fn post_json(
        &self,
        url: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        reqwest::Client::new()
            .post(url)
            .bearer_auth(self.token().await?)
            .json(body)
            .send()
            .await
            .map_err(|e| format!("pedido ao YouTube falhou: {e}"))?
            .json()
            .await
            .map_err(|e| format!("resposta do YouTube inválida: {e}"))
    }

    /// Procura o vídeo correspondente à faixa (título exato ganha ao primeiro).
    async fn search_track_id(&self, track: &Track) -> Result<Option<String>, String> {
        let query = format!("{} {}", track.title, track.artist);
        let mut url = reqwest::Url::parse("https://www.googleapis.com/youtube/v3/search")
            .expect("URL de busca do YouTube é fixa");
        url.query_pairs_mut()
            .append_pair("part", "snippet")
            .append_pair("type", "video")
            // vários resultados para conseguir escolher o título certo
            .append_pair("maxResults", "5")
            .append_pair("q", &query);

        let body = self.get(url.as_str()).await?;

        Ok(pick_best(&parse_search(&body), &track.title).map(|hit| hit.id.clone()))
    }

    /// Adiciona um vídeo já resolvido a uma playlist.
    async fn insert_video(&self, playlist_id: &str, video_id: &str) -> Result<(), String> {
        self.post_json(
            "https://www.googleapis.com/youtube/v3/playlistItems?part=snippet",
            &serde_json::json!({
                "snippet": {
                    "playlistId": playlist_id,
                    "resourceId": {"kind": "youtube#video", "videoId": video_id}
                }
            }),
        )
        .await
        .map(|_| ())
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

fn parse_search(body: &serde_json::Value) -> Vec<SearchHit> {
    body.get("items")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let id = item.pointer("/id/videoId")?.as_str()?.to_string();
                    let title = item.pointer("/snippet/title")?.as_str()?.to_string();
                    Some(SearchHit { id, title })
                })
                .collect()
        })
        .unwrap_or_default()
}

impl MusicProvider for YouTubeProvider<'_> {
    fn service_id(&self) -> &'static str {
        "youtube"
    }

    async fn resolve_track(&self, track: &Track) -> Result<Option<String>, String> {
        self.search_track_id(track).await
    }

    async fn list_playlists(&self) -> Result<Vec<Playlist>, String> {
        let body = self
            .get("https://www.googleapis.com/youtube/v3/playlists?part=snippet&mine=true")
            .await?;
        parse_playlists(&body)
    }

    async fn tracks(&self, playlist_id: &str) -> Result<Vec<Track>, String> {
        // o YouTube devolve 50 de cada vez e pagina por `pageToken`
        let mut url = reqwest::Url::parse("https://www.googleapis.com/youtube/v3/playlistItems")
            .expect("URL de playlistItems é fixa");
        url.query_pairs_mut()
            .append_pair("part", "snippet,contentDetails")
            .append_pair("maxResults", "50")
            .append_pair("playlistId", playlist_id);

        let mut tracks = Vec::new();
        for _ in 0..MAX_PAGES {
            let body = self.get(url.as_str()).await?;
            tracks.extend(parse_tracks(&body)?);

            match body.get("nextPageToken").and_then(|v| v.as_str()) {
                Some(token) => {
                    let mut next = url.clone();
                    next.query_pairs_mut().append_pair("pageToken", token);
                    url = next;
                }
                None => break,
            }
        }
        Ok(tracks)
    }

    async fn track_ids(&self, playlist_id: &str) -> Result<Vec<String>, String> {
        Ok(self
            .tracks(playlist_id)
            .await?
            .into_iter()
            .map(|t| t.id)
            .collect())
    }

    async fn create_playlist(&self, title: &str) -> Result<Playlist, String> {
        let created = self
            .post_json(
                "https://www.googleapis.com/youtube/v3/playlists?part=snippet,status",
                &serde_json::json!({
                    "snippet": {"title": title},
                    "status": {"privacyStatus": "private"}
                }),
            )
            .await?;

        Ok(Playlist {
            id: created
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or("resposta do YouTube sem id de playlist")?
                .to_string(),
            title: created
                .pointer("/snippet/title")
                .and_then(|v| v.as_str())
                .unwrap_or(title)
                .to_string(),
        })
    }

    /// Adiciona faixas já resolvidas. O YouTube não aceita lotes: é uma de cada vez.
    async fn add_resolved(&self, playlist_id: &str, ids: &[String]) -> Vec<Result<(), String>> {
        let mut outcomes = Vec::with_capacity(ids.len());

        for id in ids {
            outcomes.push(self.insert_video(playlist_id, id).await);
        }

        outcomes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::token_store::MemoryTokenStore;

    #[test]
    fn config_carrega_do_keyring() {
        let store = MemoryTokenStore::new();
        store.set("youtube", "client_id", "id-123").unwrap();
        store.set("youtube", "client_secret", "segredo").unwrap();

        let config = YouTubeConfig::load(&store).unwrap();

        assert_eq!(config.client_id, "id-123");
        assert_eq!(config.client_secret, "segredo");
        assert_eq!(config.redirect_uri, DEFAULT_REDIRECT_URI);
    }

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
                    "videoOwnerChannelTitle":"Metallica"
                },
                "contentDetails":{"videoId":"dQw4w9WgXcQ"}}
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
    fn le_candidatos_da_busca() {
        let body: serde_json::Value = serde_json::from_str(
            r#"{"items":[
                {"id":{"videoId":"abc"},"snippet":{"title":"Master of Puppets (Live)"}},
                {"id":{"videoId":"dQw4w9WgXcQ"},"snippet":{"title":"Master of Puppets"}}
            ]}"#,
        )
        .unwrap();

        let hits = parse_search(&body);

        assert_eq!(hits.len(), 2);
        assert_eq!(hits[1].id, "dQw4w9WgXcQ");
        assert_eq!(hits[1].title, "Master of Puppets");
    }

    #[test]
    fn busca_sem_resultados_devolve_lista_vazia() {
        let body: serde_json::Value = serde_json::from_str(r#"{"items":[]}"#).unwrap();

        assert!(parse_search(&body).is_empty());
    }

    #[test]
    fn resposta_sem_items_devolve_erro() {
        let body: serde_json::Value = serde_json::from_str(r#"{"error":"nope"}"#).unwrap();

        assert!(parse_playlists(&body).is_err());
        assert!(parse_tracks(&body).is_err());
    }
}
