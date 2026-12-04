# Transfer Playlist

Aplicação **desktop** (Rust + Tauri) que transfere playlists entre o **YouTube** e o
**Spotify**, nos dois sentidos. Toda a lógica corre no teu computador: os tokens
ficam no keyring do sistema e a autorização é feita numa webview da própria app.

> Não é uma aplicação web: não há servidor, domínio nem deploy.

## O que faz

- Assistente em passos: escolhes a **origem**, autorizas, escolhes a **playlist**,
  escolhes o **destino**, autorizas, e decides se escreves numa playlist **nova**
  ou **existente**.
- **Sessão de 7 dias**: passado uma semana volta a pedir autorização.
- **Correspondência inteligente**: procura o título exato da faixa no destino
  (normalizando maiúsculas e pontuação); se não existir, fica registada como falhada.
- **Lotes**: adiciona até 100 faixas por pedido ao Spotify.
- **Modo simulação** (*dry-run*): diz o que aconteceria sem escrever nada.
- **Progresso** ao vivo, faixa a faixa, e resumo final (adicionadas / falhadas).

## Pré-requisitos

| | |
|---|---|
| Rust | `rustc --version` (stable) |
| Node | 18+ (`node --version`) |
| Windows | MSVC Build Tools + WebView2 (já vem no Windows 11) |

## Configuração

1. Copia `.env.example` para `.env` e preenche (os ficheiros `.env*` nunca são versionados):

   ```ini
   YOUTUBE_CLIENT_ID=...
   YOUTUBE_CLIENT_SECRET=...
   YOUTUBE_REDIRECT_URI=http://localhost:8914/callback

   SPOTIFY_CLIENT_ID=...
   SPOTIFY_CLIENT_SECRET=...
   SPOTIFY_REDIRECT_URI=http://localhost:8915/callback
   ```

2. Regista os URIs de redirect acima nas consolas de cada serviço, e autoriza a app
   com os teus próprios escopos (YouTube: `youtube.force-ssl`; Spotify:
   `playlist-mod-private playlist-mod-public playlist-read-private user-read-private`).

   Como a app corre em `http://localhost`, as consolas costumam aceitar apps do tipo
   *Desktop/installed* — confirma o tipo de cliente ao criar a app.

## Comandos

```powershell
npm install

# desenvolvimento: abre a janela desktop
npm run tauri dev

# testes e qualidade
npm run build                       # tsc + vite build
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings

# instalador
npm run tauri build
```

## Arquitetura

Clean Architecture, sem MVC. As dependências apontam sempre para dentro:

| Camada | O que tem |
|---|---|
| `src-tauri/src/domain` | entidades (`Playlist`, `Track`, `TransferResult`) e portas (`MusicProvider`, `TokenStore`) |
| `src-tauri/src/application` | caso de uso `TransferPlaylist` — orquestra, sem saber de HTTP |
| `src-tauri/src/infrastructure` | OAuth, keyring e providers (YouTube, Spotify) |
| `src-tauri/src/interfaces` | comandos Tauri (finos) que ligam o frontend ao backend |
| `src/` | frontend (TypeScript) na webview |

Regras: o frontend nunca guarda tokens nem chama as APIs diretamente; acrescentar uma
plataforma nova (Deezer, etc.) é implementar a porta `MusicProvider` — o núcleo não muda.

## Limitações conhecidas

- Correspondência por texto: pode sugirir a faixa errada em títulos repetidos.
- O YouTube não aceita lotes: é um pedido por faixa.
- Playlists com mais de 50 faixas ainda não são paginadas.
- Deezer e outras plataformas ainda não implementadas.

## Documentação

Documentação de trabalho (estado, decisões, roadmap) vive no cofre Obsidian
`C:\Users\pedri\Desktop\Cofres\Transfer_Playlist`, fora do repositório.