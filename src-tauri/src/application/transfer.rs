use crate::domain::entities::TransferResult;
use crate::domain::ports::MusicProvider;

/// Caso de uso: transferir uma playlist da origem para o destino.
///
/// Sem SQL, HTTP ou Tauri: só as portas do domínio. Isso é o que permite
/// acrescentar Deezer sem tocar nesta lógica.
///
/// Genéricos em vez de `dyn`: `async fn` em trait não é *dyn compatible*.
pub struct TransferPlaylist<'a, S, D>
where
    S: MusicProvider,
    D: MusicProvider,
{
    source: &'a S,
    destination: &'a D,
}

impl<'a, S, D> TransferPlaylist<'a, S, D>
where
    S: MusicProvider,
    D: MusicProvider,
{
    pub fn new(source: &'a S, destination: &'a D) -> Self {
        Self {
            source,
            destination,
        }
    }

    /// Erro só quando a operação não pode sequer começar (playlist inexistente,
    /// origem sem permissões). Falhas por faixa ficam no `TransferResult`.
    pub async fn execute(&self, playlist_id: &str) -> Result<TransferResult, String> {
        let playlist = self
            .source
            .list_playlists()
            .await?
            .into_iter()
            .find(|p| p.id == playlist_id)
            .ok_or_else(|| format!("playlist {playlist_id} não existe na origem"))?;

        let tracks = self.source.tracks(&playlist.id).await?;
        let created = self.destination.create_playlist(&playlist.title).await?;

        let mut result = TransferResult::default();
        for track in tracks {
            match self.destination.add_track(&created.id, &track).await {
                Ok(()) => result.added.push(track.title),
                // uma faixa que falha não impede as restantes
                Err(reason) => result
                    .failed
                    .push(format!("{} ({}): {reason}", track.title, track.id)),
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::entities::{Playlist, Track};

    struct FakeProvider {
        service: &'static str,
        playlists: Vec<Playlist>,
        tracks: Vec<Track>,
        /// Faixas que devem falhar no destino.
        reject: Vec<String>,
    }

    impl MusicProvider for FakeProvider {
        fn service_id(&self) -> &'static str {
            self.service
        }
        async fn list_playlists(&self) -> Result<Vec<Playlist>, String> {
            Ok(self.playlists.clone())
        }
        async fn tracks(&self, _playlist_id: &str) -> Result<Vec<Track>, String> {
            Ok(self.tracks.clone())
        }
        async fn create_playlist(&self, _title: &str) -> Result<Playlist, String> {
            Ok(Playlist {
                id: "destino-1".into(),
                title: _title.to_string(),
            })
        }
        async fn add_track(&self, _playlist_id: &str, track: &Track) -> Result<(), String> {
            if self.reject.contains(&track.id) {
                return Err("indisponível no destino".into());
            }
            Ok(())
        }
    }

    fn track(id: &str, title: &str) -> Track {
        Track {
            id: id.into(),
            title: title.into(),
            artist: "artista".into(),
        }
    }

    fn playlist(id: &str, title: &str) -> Playlist {
        Playlist {
            id: id.into(),
            title: title.into(),
        }
    }

    #[tokio::test]
    async fn transfere_todas_as_faixas_e_devolve_resumo() {
        let source = FakeProvider {
            service: "origem",
            playlists: vec![playlist("p1", "As minhas músicas")],
            tracks: vec![track("t1", "Um"), track("t2", "Dois")],
            reject: vec![],
        };
        let destination = FakeProvider {
            service: "destino",
            playlists: vec![],
            tracks: vec![],
            reject: vec![],
        };

        let result = TransferPlaylist::new(&source, &destination)
            .execute("p1")
            .await
            .expect("transferência não deve falhar");

        assert_eq!(result.added, vec!["Um", "Dois"]);
        assert!(result.failed.is_empty());
    }

    #[tokio::test]
    async fn playlist_inexistente_na_origem_erro() {
        let source = FakeProvider {
            service: "origem",
            playlists: vec![playlist("p1", "outras")],
            tracks: vec![],
            reject: vec![],
        };
        let destination = FakeProvider {
            service: "destino",
            playlists: vec![],
            tracks: vec![],
            reject: vec![],
        };

        let err = TransferPlaylist::new(&source, &destination)
            .execute("nao-existe")
            .await
            .unwrap_err();

        assert!(err.contains("nao-existe"));
    }

    #[tokio::test]
    async fn faixa_rejeitada_nao_impede_as_outras() {
        let source = FakeProvider {
            service: "origem",
            playlists: vec![playlist("p1", "playlist")],
            tracks: vec![track("t1", "Um"), track("t2", "Dois")],
            reject: vec![],
        };
        let destination = FakeProvider {
            service: "destino",
            playlists: vec![],
            tracks: vec![],
            reject: vec!["t2".into()],
        };

        let result = TransferPlaylist::new(&source, &destination)
            .execute("p1")
            .await
            .expect("falhas por faixa não devem abortar");

        assert_eq!(result.added, vec!["Um"]);
        assert_eq!(result.failed.len(), 1);
        assert!(result.failed[0].contains("Dois"));
        assert!(result.failed[0].contains("indisponível no destino"));
    }
}