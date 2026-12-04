use crate::domain::entities::{Playlist, Track};
use crate::domain::ports::{MusicProvider, TokenStore};
use crate::infrastructure::oauth::{OAuthClient, OAuthConfig};
use crate::infrastructure::providers::{SearchHit, pick_best, setting};

/// Configuração OAuth do Spotify.
///
/// Lida do keyring (definida na própria app) ou, em desenvolvimento, de
/// `SPOTIFY_CLIENT_ID`, `SPOTIFY_CLIENT_SECRET` e `SPOTIFY_REDIRECT_URI`.
pub struct SpotifyConfig {
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
}

/// URI que tem de estar registado no dashboard do Spotify.
///
/// O Spotify já não aceita `localhost`: exige o IP de loopback explícito.
pub const DEFAULT_REDIRECT_URI: &str = "http://127.0.0.1:8915/callback";

impl SpotifyConfig {
    pub fn load(store: &dyn TokenStore) -> Result<Self, String> {
        Ok(Self {
            client_id: setting(store, "spotify", "client_id", "SPOTIFY_CLIENT_ID")
                .ok_or("Client ID do Spotify em falta")?,
            client_secret: setting(store, "spotify", "client_secret", "SPOTIFY_CLIENT_SECRET")
                .ok_or("Client Secret do Spotify em falta")?,
            redirect_uri: redirect_uri(store),
        })
    }
}

/// Redirect efetivo: o guardado na app, o do `.env` ou o padrão.
pub fn redirect_uri(store: &dyn TokenStore) -> String {
    setting(store, "spotify", "redirect_uri", "SPOTIFY_REDIRECT_URI")
        .unwrap_or_else(|| DEFAULT_REDIRECT_URI.to_string())
}

/// Spotify serve de origem (leitura) e de destino (escrita).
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
                    // escrita, leitura e identificação do utilizador.
                    // shortcut: mudar de escopos obriga o utilizador a
                    // reautorizar a app (novo consentimento).
                    scope: "playlist-mod-private playlist-mod-public playlist-read-private user-read-private"
                        .to_string(),
                    extra_auth_params: &[],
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

    /// Cria a playlist na conta do utilizador.
    ///
    /// Endpoint novo (`POST /me/playlists`): a partir de 2026 o Spotify deixou
    /// de aceitar `POST /users/{id}/playlists` em apps de desenvolvimento.
    async fn create_playlist_for_user(&self, title: &str) -> Result<Playlist, String> {
        let created = self
            .post_json(
                "https://api.spotify.com/v1/me/playlists",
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

fn parse_search(body: &serde_json::Value) -> Vec<SearchHit> {
    body.pointer("/tracks/items")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(SearchHit {
                        id: item.get("uri")?.as_str()?.to_string(),
                        title: item.get("name")?.as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Limite da API: 100 URIs por pedido de adição.
const ADD_BATCH_SIZE: usize = 100;

/// Teto de segurança para a paginação (evita ler playlists infinitas).
const MAX_PAGES: usize = 40;

fn parse_playlists(body: &serde_json::Value) -> Result<Vec<Playlist>, String> {
    let items = body
        .get("items")
        .and_then(|v| v.as_array())
        .ok_or("resposta sem items")?;

    items
        .iter()
        .map(|item| {
            Ok(Playlist {
                id: item
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or("resposta com playlist sem id")?
                    .to_string(),
                title: item
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("(sem nome)")
                    .to_string(),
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
            // 2026: o campo passou de `track` para `item`; aceitamos os dois
            // para continuar a funcionar com apps antigas (grandfathered).
            let track = item.get("item").or_else(|| item.get("track"))?;
            let title = track.get("name")?.as_str()?;
            // primeiro artista é o mais representativo da faixa
            let artist = track
                .pointer("/artists/0/name")
                .and_then(|v| v.as_str())
                .unwrap_or("Spotify")
                .to_string();

            Some(Ok(Track {
                id: track.get("id")?.as_str()?.to_string(),
                title: title.to_string(),
                artist,
            }))
        })
        .collect()
}

impl MusicProvider for SpotifyProvider<'_> {
    fn service_id(&self) -> &'static str {
        "spotify"
    }

    async fn resolve_track(&self, track: &Track) -> Result<Option<String>, String> {
        self.search_track(track).await
    }

    async fn list_playlists(&self) -> Result<Vec<Playlist>, String> {
        let body = self
            .get("https://api.spotify.com/v1/me/playlists?limit=50")
            .await?;
        parse_playlists(&body)
    }

    async fn tracks(&self, playlist_id: &str) -> Result<Vec<Track>, String> {
        // o Spotify pagina pelo campo `next` até deixar de haver página.
        // 2026: `/tracks` passou a `/items`.
        let mut url = format!("https://api.spotify.com/v1/playlists/{playlist_id}/items?limit=100");
        let mut tracks = Vec::new();

        for _ in 0..MAX_PAGES {
            let body = self.get(&url).await?;
            tracks.extend(parse_tracks(&body)?);

            match body.get("next").and_then(|v| v.as_str()) {
                Some(next) if next != "null" => url = next.to_string(),
                _ => break,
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
        self.create_playlist_for_user(title).await
    }

    /// Adiciona faixas já resolvidas (URIs), em lotes de 100 (limite da API).
    ///
    /// Devolve um resultado por faixa, na mesma ordem.
    async fn add_resolved(&self, playlist_id: &str, ids: &[String]) -> Vec<Result<(), String>> {
        // 2026: `/tracks` passou a `/items` (mesmo corpo `uris`).
        let url = format!("https://api.spotify.com/v1/playlists/{playlist_id}/items");
        let mut outcomes: Vec<Result<(), String>> = Vec::with_capacity(ids.len());

        for batch in ids.chunks(ADD_BATCH_SIZE) {
            let mut batch_outcomes = vec![Ok(()); batch.len()];

            if let Err(e) = self
                .post_json(&url, &serde_json::json!({"uris": batch}))
                .await
            {
                // o lote falhou: falham apenas as faixas deste pedido
                for outcome in batch_outcomes.iter_mut() {
                    *outcome = Err(format!("lote rejeitado: {e}"));
                }
            }

            outcomes.extend(batch_outcomes);
        }

        outcomes
    }
}

impl SpotifyProvider<'_> {
    async fn search_track(&self, track: &Track) -> Result<Option<String>, String> {
        let mut url = reqwest::Url::parse("https://api.spotify.com/v1/search")
            .expect("URL de busca do Spotify é fixa");
        url.query_pairs_mut()
            .append_pair("q", &search_query(track))
            .append_pair("type", "track")
            // vários resultados para conseguir escolher o título certo
            .append_pair("limit", "5");

        let body = self.get(url.as_str()).await?;

        Ok(pick_best(&parse_search(&body), &track.title).map(|hit| hit.id.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::token_store::MemoryTokenStore;

    #[test]
    fn config_carrega_do_keyring() {
        let store = MemoryTokenStore::new();
        store.set("spotify", "client_id", "id-123").unwrap();
        store.set("spotify", "client_secret", "segredo").unwrap();

        let config = SpotifyConfig::load(&store).unwrap();

        assert_eq!(config.client_id, "id-123");
        assert_eq!(config.client_secret, "segredo");
        assert_eq!(config.redirect_uri, DEFAULT_REDIRECT_URI);
    }

    fn track(title: &str, artist: &str) -> Track {
        Track {
            id: "sp-1".into(),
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
    fn le_candidatos_da_busca() {
        let body: serde_json::Value = serde_json::from_str(
            r#"{"tracks":{"items":[
                {"uri":"spotify:track:1","name":"Master of Puppets (Live)"},
                {"uri":"spotify:track:2","name":"Master of Puppets"}
            ]}}"#,
        )
        .unwrap();

        let hits = parse_search(&body);

        assert_eq!(hits.len(), 2);
        assert_eq!(hits[1].id, "spotify:track:2");
        assert_eq!(hits[1].title, "Master of Puppets");
    }

    #[test]
    fn busca_sem_resultados_devolve_lista_vazia() {
        let body: serde_json::Value = serde_json::from_str(r#"{"tracks":{"items":[]}}"#).unwrap();

        assert!(parse_search(&body).is_empty());
    }

    #[test]
    fn le_playlists_do_utilizador() {
        let body: serde_json::Value = serde_json::from_str(
            r#"{"items":[
                {"id":"37i9dQZF1DXcBWIGoYBM5M","name":"Today's Top Hits"},
                {"id":"1sB2xYyXKbmSaOnlCrgkmR","name":"Metal"}
            ]}"#,
        )
        .unwrap();

        let playlists = parse_playlists(&body).unwrap();

        assert_eq!(playlists.len(), 2);
        assert_eq!(playlists[0].id, "37i9dQZF1DXcBWIGoYBM5M");
        assert_eq!(playlists[1].title, "Metal");
    }

    #[test]
    fn le_faixas_com_o_primeiro_artista() {
        let body: serde_json::Value = serde_json::from_str(
            r#"{"items":[
                {"track":{"id":"6DVClG7rbHIt0WSesBelzG","name":"Master of Puppets",
                 "artists":[{"name":"Metallica"},{"name":"Outro"}]}},
                {"track":null}
            ]}"#,
        )
        .unwrap();

        let tracks = parse_tracks(&body).unwrap();

        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].id, "6DVClG7rbHIt0WSesBelzG");
        assert_eq!(tracks[0].title, "Master of Puppets");
        assert_eq!(tracks[0].artist, "Metallica");
    }

    #[test]
    fn le_faixas_do_formato_novo_de_2026() {
        let body: serde_json::Value = serde_json::from_str(
            r#"{"items":[
                {"item":{"id":"abc","name":"Nothing Else Matters",
                 "artists":[{"name":"Metallica"}]}},
                {"item":null}
            ]}"#,
        )
        .unwrap();

        let tracks = parse_tracks(&body).unwrap();

        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].id, "abc");
        assert_eq!(tracks[0].title, "Nothing Else Matters");
        assert_eq!(tracks[0].artist, "Metallica");
    }

    #[test]
    fn resposta_sem_items_devolve_erro() {
        let body: serde_json::Value = serde_json::from_str(r#"{"error":"nope"}"#).unwrap();

        assert!(parse_playlists(&body).is_err());
        assert!(parse_tracks(&body).is_err());
    }
}
