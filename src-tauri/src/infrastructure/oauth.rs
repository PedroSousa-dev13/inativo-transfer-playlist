use crate::domain::ports::TokenStore;

/// Fluxo OAuth 2.0 (authorization code) para serviços Google.
///
/// A decisão de arquitetura foi **webview nativa**: abrimos uma janela webview
/// da própria app na página de consentimento e capturamos o redirect.
pub struct GoogleOAuth<'a> {
    client_id: String,
    client_secret: String,
    redirect_uri: String,
    scope: String,
    store: &'a dyn TokenStore,
    service: &'static str,
}

impl<'a> GoogleOAuth<'a> {
    pub fn new(
        client_id: String,
        client_secret: String,
        redirect_uri: String,
        scope: String,
        store: &'a dyn TokenStore,
        service: &'static str,
    ) -> Self {
        Self {
            client_id,
            client_secret,
            redirect_uri,
            scope,
            store,
            service,
        }
    }


    /// URL da página de consentimento do Google.
    pub fn auth_url(&self) -> String {
        let mut url = reqwest::Url::parse("https://accounts.google.com/o/oauth2/v2/auth")
            .expect("URL base do Google é fixa");
        url.query_pairs_mut()
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", &self.redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", &self.scope)
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent");
        url.to_string()
    }

    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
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
        pairs
            .into_iter()
            .find(|(k, _)| k == "code")
            .map(|(_, v)| v)
    }

    /// Troca o código por tokens e guarda o refresh token no keyring.
    pub async fn exchange_code(&self, code: &str) -> Result<String, String> {
        let response = reqwest::Client::new()
            .post("https://oauth2.googleapis.com/token")
            .form(&[
                ("code", code),
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.as_str()),
                ("redirect_uri", self.redirect_uri.as_str()),
                ("grant_type", "authorization_code"),
            ])
            .send()
            .await
            .map_err(|e| format!("pedido de token falhou: {e}"))?;

        let body: serde_json::Value = response
            .json()
            .await
            .map_err(|e| format!("resposta de token inválida: {e}"))?;

        let access = body
            .get("access_token")
            .and_then(|v| v.as_str())
            .ok_or("resposta de token sem access_token")?
            .to_string();

        if let Some(refresh) = body.get("refresh_token").and_then(|v| v.as_str()) {
            self.store
                .set(self.service, "refresh_token", refresh)
                .map_err(|e| format!("não foi possível guardar o refresh token: {e}"))?;
        }

        Ok(access)
    }

    /// Token válido: usa o refresh token guardado, ou `None` se for preciso autenticar.
    pub async fn access_token(&self) -> Result<Option<String>, String> {
        let Some(refresh) = self
            .store
            .get(self.service, "refresh_token")
            .map_err(|e| format!("keyring indisponível: {e}"))?
        else {
            return Ok(None);
        };

        let response = reqwest::Client::new()
            .post("https://oauth2.googleapis.com/token")
            .form(&[
                ("refresh_token", refresh.as_str()),
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.as_str()),
                ("grant_type", "refresh_token"),
            ])
            .send()
            .await
            .map_err(|e| format!("renovação de token falhou: {e}"))?;

        let body: serde_json::Value = response
            .json()
            .await
            .map_err(|e| format!("resposta de renovação inválida: {e}"))?;

        let access = body
            .get("access_token")
            .and_then(|v| v.as_str())
            .ok_or("resposta de renovação sem access_token")?
            .to_string();

        Ok(Some(access))
    }

    /// Abre a janela de consentimento numa webview e devolve o código de autorização.
    ///
    /// Devolve erro se o utilizador fechar a janela sem concluir (o canal fecha).
    pub async fn authorize_in_webview(
        app: &tauri::AppHandle,
        auth_url: &str,
        redirect_uri: &str,
    ) -> Result<String, String> {
        use tauri::{WebviewUrl, WebviewWindowBuilder};

        let url = reqwest::Url::parse(auth_url).map_err(|e| e.to_string())?;
        let redirect_prefix = redirect_uri.to_string();

        // mpsc (e não oneshot) porque dois handlers diferentes podem fechar o canal:
        // a navegação para o redirect e o fecho da janela pelo utilizador.
        let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(4);

        let navigation_tx = tx.clone();
        let window = WebviewWindowBuilder::new(app, "oauth", WebviewUrl::External(url))
            .title("Iniciar sessão")
            .on_navigation(move |url| {
                if url.as_str().starts_with(&redirect_prefix) {
                    let _ = navigation_tx.try_send(url.as_str().to_string());
                    return false; // não deixa a webview navegar para o redirect
                }
                true
            })
            .build()
            .map_err(|e| format!("não foi possível abrir a janela de sessão: {e}"))?;

        // fechar a janela sem autorizar tem de desbloquear o comando
        let close_tx = tx.clone();
        window.on_window_event(move |event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                let _ = close_tx.try_send(String::new());
            }
        });

        let redirect = match rx.recv().await {
            Some(url) if !url.is_empty() => url,
            Some(_) => {
                let _ = window.close();
                return Err("autenticação cancelada".to_string());
            }
            None => {
                let _ = window.close();
                return Err("autenticação cancelada".to_string());
            }
        };
        let _ = window.close();

        Self::extract_code(&redirect)
            .ok_or_else(|| "o serviço não devolveu código de autorização".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extrai_codigo_do_redirect() {
        let url =
            "http://127.0.0.1:8914/callback?code=4/P7q7W0a&scope=email%20https://www.googleapis.com/auth/youtube.readonly";
        assert_eq!(
            GoogleOAuth::extract_code(url).as_deref(),
            Some("4/P7q7W0a")
        );
    }

    #[test]
    fn erro_do_utilizador_devolve_none() {
        let url = "http://127.0.0.1:8914/callback?error=access_denied";
        assert_eq!(GoogleOAuth::extract_code(url), None);
    }

    #[test]
    fn url_sem_codigo_devolve_none() {
        assert_eq!(GoogleOAuth::extract_code("http://127.0.0.1:8914/callback?scope=x"), None);
    }

    #[test]
    fn url_invalido_devolve_none() {
        assert_eq!(GoogleOAuth::extract_code("não é um url"), None);
    }
}
