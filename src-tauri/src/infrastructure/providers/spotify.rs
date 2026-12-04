use crate::domain::entities::{Playlist, Track};
use crate::domain::ports::{MusicProvider, TokenStore};
use crate::infrastructure::oauth::{OAuthClient, OAuthConfig};

/// Configuração OAuth do Spotify, vinda de variáveis de ambiente.
///
/// `SPOTIFY_CLIENT_ID`, `SPOTIFY_CLIENT_SECRET`, `SPOTIFY_REDIRECT_URI`.
pub struct SpotifyConfig {
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
}

impl SpotifyConfig {
    pub fn from_env() -> Result<Self, String> {
        Ok(Self {
            client_id: required("SPOTIFY_CLIENT_ID")?,
            client_secret: required("SPOTIFY_CLIENT_SECRET")?,
            redirect_uri: required("SPOTIFY_REDIRECT_URI")?,
        })
    }
}

fn required(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} não está definida (ver .env.example)"))
}

/// Destino da Fase 1: escreve no Spotify e resolve faixas pelo nome.
pub struct SpotifyProvider<'a> {
    oauth: OAuthClient<'a>,
}

impl<'a> SpotifyProvider<'a> {
    pub fn new(config: SpotifyConfig, store: &'a dyn TokenStore) -> Self {
        Self {
            oauth: OAuthClient::new(
                OAuthConfig {
                    service: "spotify",
                    authorize_url: "https://accounts.spotify.com/authorize".to_string(),
                    token_url: "https://accounts.spotify.com/api/token".to_string(),
                    client_id: config.client_id,
                    client_secret: config.client_secret,
                    redirect_uri: config.redirect_uri,
                    // escrita e identificação do utilizador.
                    // shortcut: leitura (Fase 2, Spotify como origem) exige
                    // `playlist-read-private`, a acrescentar nessa fase.
                    scope: "playlist-mod-private playlist-mod-public user-read-private"
                        .to_string(),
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

    /// Vai buscar o token pronto a usar; `None` = é preciso autorizar primeiro.
    async fn token(&self) -> Result<String, String> {
        self.oauth
            .access_token()
            .await?
            .ok_or_else(|| "sessão não iniciada no Spotify".to_string())
    }

    async fn get(&self, url: &str) -> Result<serde_json::Value, String> {
        reqwest::Client::new()
            .get(url)
            .bearer_auth(self.token().await?)
            .send()
            .await
            .map_err(|e| format!("pedido ao Spotify falhou: {e}"))?
            .json()
            .await
            .map_err(|e| format!("resposta do Spotify inválida: {e}"))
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
            .map_err(|e| format!("pedido ao Spotify falhou: {e}"))?
            .json()
            .await
            .map_err(|e| format!("resposta do Spotify inválida: {e}"))
    }

    /// Cria a playlist na conta do utilizador (é preciso o id do utilizador).
    async fn create_playlist_for_user(&self, title: &str) -> Result<Playlist, String> {
        let me = self.get("https://api.spotify.com/v1/me").await?;
        let user_id = me
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or("resposta do Spotify sem id de utilizador")?
            .to_string();

        let created = self
            .post_json(
                &format!("https://api.spotify.com/v1/users/{user_id}/playlists"),
                &serde_json::json!({"name": title, "public": false}),
            )
            .await?;

        Ok(Playlist {
            id: created
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or("resposta do Spotify sem id de playlist")?
                .to_string(),
            title: created
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(title)
                .to_string(),
        })
    }
}

fn search_query(track: &Track) -> String {
    // `track:` e `artist:` são os qualificadores da API de busca do Spotify
    format!("track:{} artist:{}", track.title, track.artist)
}

fn parse_search(body: &serde_json::Value) -> Option<String> {
    body.pointer("/tracks/items/0/uri")
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

impl MusicProvider for SpotifyProvider<'_> {
    fn service_id(&self) -> &'static str {
        "spotify"
    }

    /// Leitura ainda não precisa de scopes próprios: só existe para completar a porta.
    async fn list_playlists(&self) -> Result<Vec<Playlist>, String> {
        // shortcut: listagem de playlists chega na Fase 2 (Spotify como origem)
        Err("leitura no Spotify ainda não implementada (Fase 2)".to_string())
    }

    async fn tracks(&self, _playlist_id: &str) -> Result<Vec<Track>, String> {
        Err("leitura no Spotify ainda não implementada (Fase 2)".to_string())
    }

    async fn create_playlist(&self, title: &str) -> Result<Playlist, String> {
        self.create_playlist_for_user(title).await
    }

    /// Procura a faixa na busca do Spotify e adiciona o primeiro resultado.
    async fn add_track(&self, playlist_id: &str, track: &Track) -> Result<(), String> {
        let uri = self.search_track(track).await?;
        let body = serde_json::json!({"uris": [uri]});

        self.post_json(
            &format!("https://api.spotify.com/v1/playlists/{playlist_id}/tracks"),
            &body,
        )
        .await
        .map(|_| ())
    }
}

impl SpotifyProvider<'_> {
    async fn search_track(&self, track: &Track) -> Result<String, String> {
        let mut url = reqwest::Url::parse("https://api.spotify.com/v1/search")
            .expect("URL de busca do Spotify é fixa");
        url.query_pairs_mut()
            .append_pair("q", &search_query(track))
            .append_pair("type", "track")
            .append_pair("limit", "1");

        let body = self.get(url.as_str()).await?;

        parse_search(&body).ok_or_else(|| format!("faixa não encontrada no Spotify: {}", track.title))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::entities::Track;

    fn track(title: &str, artist: &str) -> Track {
        Track {
            id: "yt-1".into(),
            title: title.into(),
            artist: artist.into(),
        }
    }

    #[test]
    fn query_de_busca_usa_qualificadores() {
        let query = search_query(&track("Master of Puppets", "Metallica"));
        assert_eq!(query, "track:Master of Puppets artist:Metallica");
    }

    #[test]
    fn le_uri_do_primeiro_resultado() {
        let body: serde_json::Value = serde_json::from_str(
            r#"{"tracks":{"items":[{"uri":"spotify:track:6DVClG7rbHIt0WSesBelzG"}]}}"#,
        )
        .unwrap();

        assert_eq!(
            parse_search(&body).as_deref(),
            Some("spotify:track:6DVClG7rbHIt0WSesBelzG")
        );
    }

    #[test]
    fn busca_sem_resultados_devolve_none() {
        let body: serde_json::Value = serde_json::from_str(r#"{"tracks":{"items":[]}}"#).unwrap();

        assert_eq!(parse_search(&body), None);
    }
}