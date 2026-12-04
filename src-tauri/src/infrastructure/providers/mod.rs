pub mod spotify;
pub mod youtube;

use crate::domain::ports::TokenStore;

/// Configuração de OAuth: o que o utilizador guardou na app (keyring) primeiro,
/// e as variáveis de ambiente (`.env`, útil em desenvolvimento) como alternativa.
pub(crate) fn setting(
    store: &dyn TokenStore,
    service: &str,
    key: &str,
    env: &str,
) -> Option<String> {
    store
        .get(service, key)
        .ok()
        .flatten()
        .or_else(|| std::env::var(env).ok())
        .filter(|value| !value.trim().is_empty())
}

/// Candidato devolvido pela busca de um serviço.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    /// Identificador nativo do serviço (URI no Spotify, videoId no YouTube).
    pub id: String,
    /// Título como o serviço o devolve.
    pub title: String,
}

/// Normaliza um título para comparação: minúsculas, sem pontuação e espaços colados.
pub fn normalize_title(title: &str) -> String {
    title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Escolhe o candidato que melhor corresponde ao título pretendido:
/// título exato (depois de normalizado) ganha ao primeiro resultado.
pub fn pick_best<'a>(hits: &'a [SearchHit], wanted: &str) -> Option<&'a SearchHit> {
    let wanted = normalize_title(wanted);

    hits.iter()
        .find(|hit| normalize_title(&hit.title) == wanted)
        .or_else(|| hits.first())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(id: &str, title: &str) -> SearchHit {
        SearchHit {
            id: id.into(),
            title: title.into(),
        }
    }

    #[test]
    fn titulo_exato_ganha_ao_primeiro() {
        let hits = vec![
            hit("spotify:track:1", "Master of Puppets (Live)"),
            hit("spotify:track:2", "Master of Puppets"),
        ];

        assert_eq!(
            pick_best(&hits, "master of puppets").unwrap().id,
            "spotify:track:2"
        );
    }

    #[test]
    fn sem_exato_fica_o_primeiro() {
        let hits = vec![hit("a", "Música ao Vivo"), hit("b", "Outra")];

        assert_eq!(pick_best(&hits, "Música").unwrap().id, "a");
    }

    #[test]
    fn normalizacao_ignora_maiusculas_e_pontuacao() {
        assert_eq!(
            normalize_title("  Master, of PUPPETS! "),
            "master of puppets"
        );
    }

    #[test]
    fn lista_vazia_devolve_none() {
        assert!(pick_best(&[], "qualquer").is_none());
    }
}
