use crate::domain::entities::{Playlist, TransferResult};
use crate::domain::ports::MusicProvider;

/// Onde escrever no destino: playlist nova ou uma já existente.
#[derive(Clone, Debug)]
pub enum Destination {
    /// Criar playlist nova, com o nome da playlist de origem.
    New,
    /// Usar uma playlist já existente no destino.
    Existing { playlist_id: String },
}

/// Opções da transferência.
#[derive(Clone, Debug, Default)]
pub struct TransferOptions {
    /// Simular sem escrever nada: resolve as faixas e diz o que aconteceria.
    pub dry_run: bool,
}

/// Progresso enviado à interface enquanto a transferência corre.
#[derive(Clone, Debug, serde::Serialize)]
pub struct ProgressEvent {
    pub done: usize,
    pub total: usize,
    pub title: String,
}

type ProgressFn<'a> = &'a (dyn Fn(ProgressEvent) + Send + Sync);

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
    pub async fn execute(
        &self,
        playlist_id: &str,
        destination: Destination,
        options: &TransferOptions,
        on_progress: Option<ProgressFn<'_>>,
    ) -> Result<TransferResult, String> {
        let playlist = self
            .source
            .list_playlists()
            .await?
            .into_iter()
            .find(|p| p.id == playlist_id)
            .ok_or_else(|| format!("playlist {playlist_id} não existe na origem"))?;

        let tracks = self.source.tracks(&playlist.id).await?;
        // em dry-run não se cria nem toca na playlist de destino
        let target = match options.dry_run {
            false => Some(self.target(&playlist.title, destination).await?),
            true => None,
        };

        let mut result = TransferResult::default();
        let total = tracks.len();

        match (options.dry_run, target) {
            // dry-run: só resolver, mostra o que aconteceria (progresso ao vivo)
            (true, _) => {
                for (index, track) in tracks.iter().enumerate() {
                    match self.destination.resolve_track(track).await {
                        Ok(Some(_)) => result.added.push(track.title.clone()),
                        Ok(None) => result
                            .failed
                            .push(format!("{}: não encontrada no destino", track.title)),
                        Err(e) => result.failed.push(format!("{}: {e}", track.title)),
                    }
                    self.report(index + 1, total, &track.title, on_progress);
                }
            }
            // escrita: um único pedido de adição, em lotes dentro do provider
            (false, Some(playlist)) => {
                let outcomes = self.destination.add_tracks(&playlist.id, &tracks).await;

                for ((index, track), outcome) in tracks.iter().enumerate().zip(outcomes) {
                    match outcome {
                        Ok(()) => result.added.push(track.title.clone()),
                        Err(e) => result.failed.push(format!("{}: {e}", track.title)),
                    }
                    self.report(index + 1, total, &track.title, on_progress);
                }
            }
            // dry-run sem destino resolvido não escreve nada
            (false, None) => {}
        }

        Ok(result)
    }

    fn report(&self, done: usize, total: usize, title: &str, on_progress: Option<ProgressFn<'_>>) {
        if let Some(on_progress) = on_progress {
            on_progress(ProgressEvent {
                done,
                total,
                title: title.to_string(),
            });
        }
    }

    async fn target(&self, title: &str, destination: Destination) -> Result<Playlist, String> {
        match destination {
            // playlist nova fica com o nome da playlist de origem
            Destination::New => self.destination.create_playlist(title).await,
            Destination::Existing { playlist_id } => {
                // confirma que a playlist existe antes de escrever lá
                self.destination
                    .list_playlists()
                    .await?
                    .into_iter()
                    .find(|p| p.id == playlist_id)
                    .ok_or_else(|| format!("playlist {playlist_id} não existe no destino"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::entities::Track;

    struct FakeProvider {
        service: &'static str,
        playlists: Vec<Playlist>,
        tracks: Vec<Track>,
        /// Faixas (por id) que o destino recusa.
        reject: Vec<String>,
        /// Faixas que o destino não encontra.
        missing: Vec<String>,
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
        async fn resolve_track(&self, track: &Track) -> Result<Option<String>, String> {
            if self.missing.contains(&track.id) {
                return Ok(None);
            }
            Ok(Some(format!("serviço://faixa/{}", track.id)))
        }
        async fn add_tracks(&self, _playlist_id: &str, tracks: &[Track]) -> Vec<Result<(), String>> {
            tracks
                .iter()
                .map(|track| {
                    if self.reject.contains(&track.id) {
                        Err("indisponível no destino".to_string())
                    } else {
                        Ok(())
                    }
                })
                .collect()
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

    fn source_with(playlists: Vec<Playlist>, tracks: Vec<Track>) -> FakeProvider {
        FakeProvider {
            service: "origem",
            playlists,
            tracks,
            reject: vec![],
            missing: vec![],
        }
    }

    fn destination() -> FakeProvider {
        FakeProvider {
            service: "destino",
            playlists: vec![],
            tracks: vec![],
            reject: vec![],
            missing: vec![],
        }
    }

    fn options(dry_run: bool) -> TransferOptions {
        TransferOptions { dry_run }
    }

    #[tokio::test]
    async fn transfere_todas_as_faixas_e_devolve_resumo() {
        let source = source_with(
            vec![playlist("p1", "As minhas músicas")],
            vec![track("t1", "Um"), track("t2", "Dois")],
        );
        let destination = destination();

        let result = TransferPlaylist::new(&source, &destination)
            .execute("p1", Destination::New, &options(false), None)
            .await
            .expect("transferência não deve falhar");

        assert_eq!(result.added, vec!["Um", "Dois"]);
        assert!(result.failed.is_empty());
    }

    #[tokio::test]
    async fn playlist_inexistente_na_origem_erro() {
        let source = source_with(vec![playlist("p1", "outras")], vec![]);
        let destination = destination();

        let err = TransferPlaylist::new(&source, &destination)
            .execute("nao-existe", Destination::New, &options(false), None)
            .await
            .unwrap_err();

        assert!(err.contains("não existe na origem"), "erro foi: {err}");
    }

    #[tokio::test]
    async fn faixa_rejeitada_nao_impede_as_outras() {
        let mut destination = destination();
        destination.reject.push("t2".into());
        let source = source_with(
            vec![playlist("p1", "playlist")],
            vec![track("t1", "Um"), track("t2", "Dois")],
        );

        let result = TransferPlaylist::new(&source, &destination)
            .execute("p1", Destination::New, &options(false), None)
            .await
            .expect("falhas por faixa não devem abortar");

        assert_eq!(result.added, vec!["Um"]);
        assert_eq!(result.failed.len(), 1);
        assert!(result.failed[0].contains("Dois"));
    }

    #[tokio::test]
    async fn destino_existente_e_usado_sem_criar_outro() {
        let mut destination = destination();
        // o destino tem de conhecer a playlist escolhida pelo utilizador
        destination.playlists.push(playlist("destino-9", "Minha lista antiga"));
        let source = source_with(
            vec![playlist("p1", "playlist")],
            vec![track("t1", "Um")],
        );

        let result = TransferPlaylist::new(&source, &destination)
            .execute(
                "p1",
                Destination::Existing {
                    playlist_id: "destino-9".to_string(),
                },
                &options(false),
                None,
            )
            .await
            .expect("transferência para playlist existente não deve falhar");

        assert_eq!(result.added, vec!["Um"]);
    }

    #[tokio::test]
    async fn destino_existente_inexistente_devolve_erro() {
        let source = source_with(
            vec![playlist("p1", "playlist")],
            vec![track("t1", "Um")],
        );
        let destination = destination();

        let err = TransferPlaylist::new(&source, &destination)
            .execute(
                "p1",
                Destination::Existing {
                    playlist_id: "nao-existe".to_string(),
                },
                &options(false),
                None,
            )
            .await
            .unwrap_err();

        assert!(err.contains("não existe no destino"), "erro foi: {err}");
    }

    #[tokio::test]
    async fn dry_run_nao_escreve_e_lista_o_que_aconteceria() {
        let source = source_with(
            vec![playlist("p1", "playlist")],
            vec![track("t1", "Um"), track("t2", "Dois")],
        );
        let mut destination = destination();
        destination.missing.push("t2".into());

        let result = TransferPlaylist::new(&source, &destination)
            .execute("p1", Destination::New, &options(true), None)
            .await
            .expect("dry-run não deve falhar");

        // "Um" seria adicionada; "Dois" não existe no destino
        assert_eq!(result.added, vec!["Um"]);
        assert_eq!(result.failed.len(), 1);
        assert!(result.failed[0].contains("Dois"));
    }

    #[tokio::test]
    async fn progresso_avanca_ate_ao_total() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let source = source_with(
            vec![playlist("p1", "playlist")],
            vec![track("t1", "Um"), track("t2", "Dois"), track("t3", "Três")],
        );
        let destination = destination();

        let events = AtomicUsize::new(0);
        let last_done = AtomicUsize::new(0);
        let on_progress = |event: ProgressEvent| {
            events.fetch_add(1, Ordering::SeqCst);
            last_done.store(event.done, Ordering::SeqCst);
        };

        TransferPlaylist::new(&source, &destination)
            .execute("p1", Destination::New, &options(false), Some(&on_progress))
            .await
            .expect("transferência não deve falhar");

        assert_eq!(events.load(Ordering::SeqCst), 3);
        assert_eq!(last_done.load(Ordering::SeqCst), 3);
    }
}