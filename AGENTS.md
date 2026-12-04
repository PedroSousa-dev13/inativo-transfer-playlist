# AGENTS.md — Transfer_Playlist

## Regras obrigatórias para toda a sessão de IA

1. **Usar sempre a skill `ponytail`** (`.opencode/skills/ponytail/SKILL.md`, nível `full` por defeito). Antes de escrever, listar callers, testes, fixtures e config afetados; fazer a menor mudança que resolve tudo; nunca cortar validação, segurança ou tratamento de erro. Terminar com 1–2 linhas: o que não foi feito/verificado e riscos.
2. **Seguir sempre Clean Architecture** (Ports and Adapters). Sem MVC. Camadas: `domain` → `application` → `infrastructure` → `interfaces`; `presentation` é o frontend Tauri. Dependências apontam sempre para dentro; traits Rust são as portas.
3. **É desktop, não web.** Tauri com backend Rust e webview nativa: instalador local, sem site, servidor ou deploy web.

## Stack e comandos

Rust + Tauri. Windows: Rust, Node, MSVC Build Tools, WebView2.

```powershell
npm install
npm run tauri dev       # abre a janela desktop
npm run tauri build     # gera o instalador

cd src-tauri
cargo test
cargo clippy -- -D warnings
```

## Estrutura

`src-tauri/src/{domain,application,infrastructure,interfaces}/` + `src/` (frontend). Ver `C:\Users\pedri\Desktop\Cofres\Transfer_Playlist\Transfer Playlist - Estrutura de Pastas.md`.

## Documentação

Cofre Obsidian: `C:\Users\pedri\Desktop\Cofres\Transfer_Playlist`. Regras completas: `Transfer Playlist - Guia para Agentes.md`. Estado e pendências: `Transfer Playlist - Estado Atual e Pendências.md`.

## Decisões já tomadas

- Objetivo: transferir playlists YouTube ↔ Spotify. Deezer está fora de âmbito (portal de developers fechado a novas apps desde 2024). Nunca expor credenciais.
- Desktop nativa com Tauri, backend Rust (`src-tauri/`), frontend TS em `src/`.
- Clean Architecture (sem MVC) — ver camadas e proibições em `Transfer Playlist - Guia para Agentes.md`.
- OAuth: browser do sistema com servidor loopback. Tokens: keyring do sistema (em `infrastructure`).
- Primeiro caminho: YouTube → Spotify; depois Spotify → YouTube.
- `.gitignore` passa a incluir `node_modules/`, `dist/`, `src-tauri/target/` e ficheiros `.env*` — nunca versionar segredos.