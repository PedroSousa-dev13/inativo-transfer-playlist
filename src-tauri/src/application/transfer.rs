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

        // 1) resolver todas as faixas no destino
        let mut pending: Vec<(String, String)> = Vec::new(); // (id resolvido, título)
        for (index, track) in tracks.iter().enumerate() {
            match self.destination.resolve_track(track).await {
                Ok(Some(id)) => pending.push((id, track.title.clone())),
                Ok(None) => result
                    .failed
                    .push(format!("{}: não encontrada no destino", track.title)),
                Err(e) => result.failed.push(format!("{}: {e}", track.title)),
            }
            self.report(index + 1, total, &track.title, on_progress);
        }

        // 2) escrever, salvo em dry-run
        if let Some(target) = target {
            let existing = self
                .destination
                .track_ids(&target.id)
                .await
                .unwrap_or_default();

            // não duplicar o que já lá está
            let (already_there, to_add): (Vec<_>, Vec<_>) = pending
                .into_iter()
                .partition(|(id, _)| existing.contains(id));
            result
                .skipped
                .extend(already_there.into_iter().map(|(_, title)| title));

            let ids: Vec<String> = to_add.iter().map(|(id, _)| id.clone()).collect();
            let outcomes = self.add_with_retry(&target.id, &ids).await;

            for ((_, title), outcome) in to_add.into_iter().zip(outcomes) {
                match outcome {
                    Ok(()) => result.added.push(title),
                    Err(e) => result.failed.push(format!("{title}: {e}")),
                }
            }
        } else {
            // dry-run: o que foi resolvido é o que seria adicionado
            result
                .added
                .extend(pending.into_iter().map(|(_, title)| title));
        }

        Ok(result)
    }

    /// Adiciona em lote; as faixas que falharem têm uma segunda tentativa.
    async fn add_with_retry(&self, playlist_id: &str, ids: &[String]) -> Vec<Result<(), String>> {
        let mut outcomes = self.destination.add_resolved(playlist_id, ids).await;

        let retry: Vec<String> = ids
            .iter()
            .zip(&outcomes)
            .filter(|(_, outcome)| outcome.is_err())
            .map(|(id, _)| id.clone())
            .collect();

        if !retry.is_empty() {
            let second = self.destination.add_resolved(playlist_id, &retry).await;
            for (outcome, retry_outcome) in outcomes
                .iter_mut()
                .filter(|outcome| outcome.is_err())
                .zip(second)
            {
                *outcome = retry_outcome;
            }
        }

        outcomes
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
    use std::cell::Cell;

    struct FakeProvider {
        service: &'static str,
        playlists: Vec<Playlist>,
        tracks: Vec<Track>,
        /// Faixas que o destino recusa sempre.
        reject: Vec<String>,
        /// Faixas que falham só na primeira tentativa (para testar o retry).
        reject_once: Vec<String>,
        /// Faixas que o destino não encontra.
        missing: Vec<String>,
        /// Identificadores já presentes na playlist de destino.
        existing: Vec<String>,
        /// Número de chamadas de adição.
        add_calls: Cell<usize>,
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
        async fn track_ids(&self, _playlist_id: &str) -> Result<Vec<String>, String> {
            Ok(self.existing.clone())
        }
        async fn add_resolved(
            &self,
            _playlist_id: &str,
            ids: &[String],
        ) -> Vec<Result<(), String>> {
            self.add_calls.set(self.add_calls.get() + 1);
            let first_attempt = self.add_calls.get() <= 1;

            ids.iter()
                .map(|id| {
                    let plain = id.replace("serviço://faixa/", "");
                    if self.reject.contains(&plain)
                        || (first_attempt && self.reject_once.contains(&plain))
                    {
                        Err("instabilidade de rede".to_string())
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
            reject_once: vec![],
            missing: vec![],
            existing: vec![],
            add_calls: Cell::new(0),
        }
    }

    fn destination() -> FakeProvider {
        FakeProvider {
            service: "destino",
            playlists: vec![],
            tracks: vec![],
            reject: vec![],
            reject_once: vec![],
            missing: vec![],
            existing: vec![],
            add_calls: Cell::new(0),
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
        assert!(result.skipped.is_empty());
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
        destination
            .playlists
            .push(playlist("destino-9", "Minha lista antiga"));
        let source = source_with(vec![playlist("p1", "playlist")], vec![track("t1", "Um")]);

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
        let source = source_with(vec![playlist("p1", "playlist")], vec![track("t1", "Um")]);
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

    #[tokio::test]
    async fn faixa_ja_no_destino_nao_e_duplicada() {
        let mut destination = destination();
        destination
            .playlists
            .push(playlist("destino-1", "já existente"));
        destination.existing.push("serviço://faixa/t1".to_string());

        let source = source_with(
            vec![playlist("p1", "playlist")],
            vec![track("t1", "Um"), track("t2", "Dois")],
        );

        let result = TransferPlaylist::new(&source, &destination)
            .execute(
                "p1",
                Destination::Existing {
                    playlist_id: "destino-1".to_string(),
                },
                &options(false),
                None,
            )
            .await
            .expect("transferência não deve falhar");

        assert_eq!(result.added, vec!["Dois"]);
        assert_eq!(result.skipped, vec!["Um"]);
    }

    #[tokio::test]
    async fn falha_de_rede_tem_segunda_tentativa() {
        let mut destination = destination();
        // só falha na primeira chamada: o retry tem de salvar a faixa
        destination.reject_once.push("t1".into());
        let source = source_with(vec![playlist("p1", "playlist")], vec![track("t1", "Um")]);

        let result = TransferPlaylist::new(&source, &destination)
            .execute("p1", Destination::New, &options(false), None)
            .await
            .expect("transferência não deve falhar");

        assert_eq!(result.added, vec!["Um"], "o retry devia ter recuperado");
        assert!(result.failed.is_empty());
    }
}
