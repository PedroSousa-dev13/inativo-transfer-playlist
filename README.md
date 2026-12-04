# Transfer Playlist

Aplicação **desktop** (Rust + Tauri) que transfere playlists entre o **YouTube** e o
**Spotify**, nos dois sentidos. Toda a lógica corre no teu computador: os tokens
ficam no keyring do sistema e a autorização abre no browser do sistema
(onde a sessão do Google/Spotify já está iniciada).

> Não é uma aplicação web: não há servidor, domínio nem deploy.

## O que faz

- Assistente em passos: escolhes a **origem**, autorizas, escolhes a **playlist**,
  escolhes o **destino**, autorizas, e decides se escreves numa playlist **nova**
  ou **existente**.
- **Configuração na própria app**: no primeiro uso, colas o Client ID/Secret de cada
  serviço; ficam no keyring do sistema (nunca no projeto) e o login abre logo a seguir.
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

A app pede as credenciais no primeiro uso: clicas numa plataforma, colas o
**Client ID** e o **Client Secret** e ela abre logo a página de login. As chaves
ficam no keyring do sistema (Windows Credential Manager / Keychain / Secret Service).
O ecrã indica o *redirect URI* exato a registar em cada consola.

Para obter as chaves (uma vez só, gratuito):

1. **YouTube** — cria um projeto em [Google Cloud](https://console.cloud.google.com/),
   ativa a *YouTube Data API v3*, configura o ecrã de consentimento (Externo) e cria
   credenciais do tipo **Aplicação de desktop**. Usa o redirect mostrado na app.
2. **Spotify** — cria uma app em [developer.spotify.com/dashboard](https://developer.spotify.com/dashboard)
   e adiciona o redirect mostrado na app.

O guia detalhado, com o passo a passo das consolas, está no cofre Obsidian
(nota *Guia de Credenciais*).

> Em desenvolvimento também podes usar um `.env` (copia `.env.example`). As
> variáveis de ambiente são apenas alternativa; o keyring tem prioridade.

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

- Correspondência por texto: pode sugerir a faixa errada em títulos repetidos.
- O YouTube não aceita lotes: é um pedido por faixa.
- Deezer: **não é suportável** — o portal de developers está fechado a novas apps desde 2024 (sem OAuth não é possível criar playlists). Outras plataformas (Apple Music, TIDAL) têm restrições semelhantes de acesso.

## Documentação

Documentação de trabalho (estado, decisões, roadmap) vive no cofre Obsidian
`C:\Users\pedri\Desktop\Cofres\Transfer_Playlist`, fora do repositório.