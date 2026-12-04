use crate::domain::ports::TokenStore;

/// Sessão dura 7 dias: passado esse tempo o utilizador volta a autorizar.
/// (pedido do Pedro; os refresh tokens dos serviços não expiram por si.)
const SESSION_MAX_SECS: u64 = 7 * 24 * 60 * 60;

/// Configuração do cliente OAuth: quem é o serviço e onde autorizar.
pub struct OAuthConfig {
    pub service: &'static str,
    pub authorize_url: String,
    pub token_url: String,
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
    pub scope: String,
    /// Parâmetros extra do serviço (ex.: o Google precisa de
    /// `access_type=offline` para devolver refresh token).
    pub extra_auth_params: &'static [(&'static str, &'static str)],
}

/// Cliente OAuth 2.0 (authorization code) para qualquer serviço.
///
/// A autorização abre no **browser do sistema** (onde o utilizador já tem
/// sessão) e o redirect é apanhado por um servidor loopback temporário.
///
/// Serve o YouTube (endpoints Google) e o Spotify; só muda a configuração.
pub struct OAuthClient<'a> {
    config: OAuthConfig,
    store: &'a dyn TokenStore,
}

impl<'a> OAuthClient<'a> {
    pub fn new(config: OAuthConfig, store: &'a dyn TokenStore) -> Self {
        Self { config, store }
    }

    /// URL da página de consentimento do serviço.
    pub fn auth_url(&self) -> String {
        let mut url = reqwest::Url::parse(&self.config.authorize_url)
            .expect("URL de autorização inválida na configuração");
        {
            let mut query = url.query_pairs_mut();
            query
                .append_pair("client_id", &self.config.client_id)
                .append_pair("redirect_uri", &self.config.redirect_uri)
                .append_pair("response_type", "code")
                .append_pair("scope", &self.config.scope);
            for (key, value) in self.config.extra_auth_params {
                query.append_pair(key, value);
            }
        }
        url.to_string()
    }

    pub fn redirect_uri(&self) -> &str {
        &self.config.redirect_uri
    }

    /// Extrai o `code` de um URL de redirect (`...?code=...&scope=...`).
    /// Devolve `None` quando o utilizador negou o acesso.
    pub fn extract_code(redirect_url: &str) -> Option<String> {
        let url = reqwest::Url::parse(redirect_url).ok()?;
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();

        if pairs.iter().any(|(k, _)| k == "error") {
            return None;
        }
        pairs.into_iter().find(|(k, _)| k == "code").map(|(_, v)| v)
    }

    /// Troca o código por tokens e guarda o refresh token no keyring.
    pub async fn exchange_code(&self, code: &str) -> Result<String, String> {
        let body = self
            .token_request(&[
                ("code", code),
                ("grant_type", "authorization_code"),
                ("client_id", self.config.client_id.as_str()),
                ("client_secret", self.config.client_secret.as_str()),
                ("redirect_uri", self.config.redirect_uri.as_str()),
            ])
            .await?;

        let access = token_string(&body, "access_token")?;
        // a data de autorização só conta a partir do consentimento, não das renovações
        self.store
            .set(
                self.config.service,
                "authorized_at",
                &now_secs().to_string(),
            )
            .map_err(|e| format!("não foi possível guardar a data de autorização: {e}"))?;
        self.save_tokens(&body);
        Ok(access)
    }

    /// Token pronto a usar; `None` = é preciso autorizar primeiro.
    ///
    /// Renova automaticamente quando o token guardado expirou.
    /// Passados 7 dias desde a autorização, devolve `None` para forçar novo login.
    pub async fn access_token(&self) -> Result<Option<String>, String> {
        if !self.authorized().await {
            return Ok(None);
        }

        let Some(refresh) = self
            .store
            .get(self.config.service, "refresh_token")
            .map_err(|e| format!("keyring indisponível: {e}"))?
        else {
            return Ok(None);
        };

        let stored = self
            .store
            .get(self.config.service, "access_token")
            .map_err(|e| format!("keyring indisponível: {e}"))?;

        if !self.expired().await && stored.is_some() {
            return Ok(stored);
        }

        let body = self
            .token_request(&[
                ("refresh_token", refresh.as_str()),
                ("grant_type", "refresh_token"),
                ("client_id", self.config.client_id.as_str()),
                ("client_secret", self.config.client_secret.as_str()),
            ])
            .await?;

        let access = token_string(&body, "access_token")?;
        self.save_tokens(&body);
        Ok(Some(access))
    }

    /// `true` se existe sessão válida (dentro dos 7 dias).
    pub async fn authorized(&self) -> bool {
        let stored = match self.store.get(self.config.service, "authorized_at") {
            Ok(Some(stored)) => stored,
            _ => return false,
        };

        match stored.parse::<u64>() {
            Ok(authorized_at) => now_secs().saturating_sub(authorized_at) <= SESSION_MAX_SECS,
            Err(_) => false,
        }
    }

    async fn token_request(&self, form: &[(&str, &str)]) -> Result<serde_json::Value, String> {
        let response = reqwest::Client::new()
            .post(&self.config.token_url)
            .form(form)
            .send()
            .await
            .map_err(|e| format!("pedido de token falhou: {e}"))?;

        response
            .json()
            .await
            .map_err(|e| format!("resposta de token inválida: {e}"))
    }

    fn save_tokens(&self, body: &serde_json::Value) {
        if let Some(refresh) = body.get("refresh_token").and_then(|v| v.as_str()) {
            match self
                .store
                .set(self.config.service, "refresh_token", refresh)
            {
                Ok(()) => {}
                Err(e) => eprintln!("não foi possível guardar o refresh token: {e}"),
            }
        }
        if let Some(access) = body.get("access_token").and_then(|v| v.as_str()) {
            match self.store.set(self.config.service, "access_token", access) {
                Ok(()) => {}
                Err(e) => eprintln!("não foi possível guardar o access token: {e}"),
            }
        }

        // expiração: agora + expires_in - 60s de margem
        let expires_at = now_secs()
            + body
                .get("expires_in")
                .and_then(|v| v.as_u64())
                .unwrap_or(3600)
            - 60;
        match self
            .store
            .set(self.config.service, "expires_at", &expires_at.to_string())
        {
            Ok(()) => {}
            Err(e) => eprintln!("não foi possível guardar a expiração do token: {e}"),
        }
    }

    async fn expired(&self) -> bool {
        match self.store.get(self.config.service, "expires_at") {
            Ok(Some(stored)) => match stored.parse::<u64>() {
                Ok(expires_at) => now_secs() >= expires_at,
                Err(_) => true,
            },
            _ => true,
        }
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

fn token_string(body: &serde_json::Value, key: &str) -> Result<String, String> {
    body.get(key)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| format!("resposta de token sem {key}"))
}

/// Abre a página de consentimento no browser do sistema e devolve o código
/// de autorização apanhado por um servidor loopback temporário.
///
/// O servidor só escuta no endereço do `redirect_uri` e encerra após o
/// primeiro callback válido (ou ao fim de 5 minutos).
pub async fn authorize_in_browser(
    app: &tauri::AppHandle,
    auth_url: &str,
    redirect_uri: &str,
) -> Result<String, String> {
    use tauri_plugin_opener::OpenerExt;
    use tokio::io::AsyncReadExt;

    let redirect =
        reqwest::Url::parse(redirect_uri).map_err(|e| format!("redirect URI inválido: {e}"))?;
    let port = redirect
        .port_or_known_default()
        .ok_or("redirect URI sem porta")?;
    let callback_path = redirect.path().to_string();

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|e| format!("não foi possível abrir a porta {port} para o callback: {e}"))?;

    app.opener()
        .open_url(auth_url.to_string(), None::<&str>)
        .map_err(|e| format!("não foi possível abrir o browser: {e}"))?;

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(300);

    loop {
        let Ok(Ok((mut stream, _))) = tokio::time::timeout_at(deadline, listener.accept()).await
        else {
            return Err("autenticação cancelada ou expirada".to_string());
        };

        // 5s por ligação: um "preconnect" do browser não pode bloquear o callback.
        let mut buffer = vec![0u8; 8192];
        let Ok(Ok(read)) =
            tokio::time::timeout(std::time::Duration::from_secs(5), stream.read(&mut buffer)).await
        else {
            continue;
        };

        let request = String::from_utf8_lossy(&buffer[..read]);
        let Some(target) = request_target(&request) else {
            respond(&mut stream, "400 Bad Request", "Pedido inválido.").await;
            continue;
        };

        let Ok(url) = reqwest::Url::parse(&format!("http://127.0.0.1:{port}{target}")) else {
            respond(&mut stream, "400 Bad Request", "Pedido inválido.").await;
            continue;
        };

        if url.path() != callback_path {
            respond(&mut stream, "404 Not Found", "Nada aqui.").await;
            continue;
        }

        if url.query_pairs().any(|(key, _)| key == "error") {
            respond(
                &mut stream,
                "200 OK",
                "Autorização recusada. Podes fechar esta janela e voltar à aplicação.",
            )
            .await;
            return Err("autenticação recusada no serviço".to_string());
        }

        let Some(code) = OAuthClient::extract_code(url.as_str()) else {
            respond(
                &mut stream,
                "200 OK",
                "O serviço não devolveu código de autorização. Podes fechar esta janela e voltar à aplicação.",
            )
            .await;
            return Err("o serviço não devolveu código de autorização".to_string());
        };

        respond(
            &mut stream,
            "200 OK",
            "Autorização concluída. Podes fechar esta janela e voltar à aplicação.",
        )
        .await;
        return Ok(code);
    }
}

/// Alvo do pedido HTTP (`GET /callback?code=... HTTP/1.1` → `/callback?...`).
fn request_target(request: &str) -> Option<&str> {
    request.lines().next()?.split_whitespace().nth(1)
}

async fn respond(stream: &mut tokio::net::TcpStream, status: &str, message: &str) {
    use tokio::io::AsyncWriteExt;

    let body = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Transfer Playlist</title>\
         <body style=\"font-family:system-ui;padding:3rem;text-align:center\">\
         <h1>Transfer Playlist</h1><p>{message}</p></body>"
    );
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.flush().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::token_store::MemoryTokenStore;

    fn client(store: &MemoryTokenStore) -> OAuthClient<'_> {
        OAuthClient::new(
            OAuthConfig {
                service: "teste",
                authorize_url: "https://exemplo/authorize".into(),
                token_url: "https://exemplo/token".into(),
                client_id: "id".into(),
                client_secret: "segredo".into(),
                redirect_uri: "http://localhost/cb".into(),
                scope: "escopo".into(),
                extra_auth_params: &[],
            },
            store,
        )
    }

    #[tokio::test]
    async fn sessao_valida_nos_7_dias() {
        let store = MemoryTokenStore::new();
        store
            .set("teste", "authorized_at", &now_secs().to_string())
            .unwrap();

        assert!(client(&store).authorized().await);
    }

    #[tokio::test]
    async fn sessao_expira_ao_fim_de_7_dias() {
        let store = MemoryTokenStore::new();
        let ha_8_dias = now_secs().saturating_sub(8 * 24 * 60 * 60);
        store
            .set("teste", "authorized_at", &ha_8_dias.to_string())
            .unwrap();

        assert!(!client(&store).authorized().await);
    }

    #[tokio::test]
    async fn sem_sessao_nao_esta_autorizado() {
        let store = MemoryTokenStore::new();

        assert!(!client(&store).authorized().await);
    }

    #[test]
    fn extrai_codigo_do_redirect() {
        let url = "http://127.0.0.1:8914/callback?code=4/P7q7W0a&scope=email%20https://www.googleapis.com/auth/youtube.readonly";
        assert_eq!(OAuthClient::extract_code(url).as_deref(), Some("4/P7q7W0a"));
    }

    #[test]
    fn erro_do_utilizador_devolve_none() {
        let url = "http://127.0.0.1:8914/callback?error=access_denied";
        assert_eq!(OAuthClient::extract_code(url), None);
    }

    #[test]
    fn url_sem_codigo_devolve_none() {
        assert_eq!(
            OAuthClient::extract_code("http://127.0.0.1:8914/callback?scope=x"),
            None
        );
    }

    #[test]
    fn url_invalido_devolve_none() {
        assert_eq!(OAuthClient::extract_code("não é um url"), None);
    }

    #[test]
    fn extrai_o_alvo_do_pedido_http() {
        let request = "GET /callback?code=abc&scope=x HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";

        assert_eq!(request_target(request), Some("/callback?code=abc&scope=x"));
    }

    #[test]
    fn pedido_sem_alvo_devolve_none() {
        assert_eq!(request_target(""), None);
        assert_eq!(request_target("GET"), None);
    }
}
