import { invoke, Channel } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";

type Service = "youtube" | "spotify";

interface Playlist {
  id: string;
  title: string;
}

interface TransferResult {
  added: string[];
  /** Já estavam no destino — não duplicadas. */
  skipped: string[];
  failed: string[];
}

/** Estado da configuração OAuth de um serviço. */
interface ConfigStatus {
  configured: boolean;
  redirect_uri: string;
}

/** Progresso enviado pelo backend, faixa a faixa. */
interface Progress {
  done: number;
  total: number;
  title: string;
}

/** Estado do assistente de transferência. */
interface Wizard {
  source?: Service;
  destination?: Service;
  playlist?: Playlist;
  target?: Playlist;
  /** `undefined` = criar playlist nova com o nome da origem. */
  targetPlaylistId?: string;
}

const wizard: Wizard = {};

/** Serviço cujas credenciais estão a ser configuradas e passo para onde voltar. */
let setupService: Service | undefined;
let setupBackTo = "step-source";

function setStatus(text: string) {
  const el = document.querySelector("#status");
  if (el) el.textContent = text;
}

function show(id: string | null) {
  for (const section of document.querySelectorAll<HTMLElement>("section")) {
    section.hidden = section.id !== id;
  }
}

function fill(service: Service) {
  return service === "youtube" ? "YouTube" : "Spotify";
}

function renderPlaylistChoice(
  container: HTMLUListElement,
  service: Service,
  playlists: Playlist[],
  onPick: (playlist: Playlist) => void,
) {
  container.replaceChildren(
    ...playlists.map((playlist) => {
      const item = document.createElement("li");
      item.className = "playlist-row";

      const pick = document.createElement("button");
      pick.type = "button";
      pick.className = "playlist-button";

      const label = document.createElement("span");
      label.className = "label";
      label.textContent = playlist.title;

      const hint = document.createElement("span");
      hint.className = "hint";
      hint.textContent = service === "youtube" ? "→ Spotify" : "→ YouTube";

      pick.append(label, hint);
      pick.addEventListener("click", () => onPick(playlist));

      item.append(pick);
      return item;
    }),
  );
}

/** `true` se há sessão válida; ignora erros (tratados a seguir). */
async function hasSession(service: Service): Promise<boolean> {
  try {
    return await invoke<boolean>("authorized", { service });
  } catch {
    return false;
  }
}

/** `true` se o serviço já tem Client ID/Secret guardados no keyring. */
async function isConfigured(service: Service): Promise<boolean> {
  try {
    const status = await invoke<ConfigStatus>("config_status", { service });
    return status.configured;
  } catch {
    return false;
  }
}

/**
 * Escolher uma plataforma abre **imediatamente** a página de autorização
 * desse serviço, sem ecrãs intermédios. Se ainda faltarem as credenciais OAuth,
 * mostra a configuração em vez do erro técnico.
 */
async function ensureLogin(service: Service): Promise<boolean> {
  const backTo = service === wizard.source ? "step-source" : "step-destination";

  if (!(await isConfigured(service))) {
    await showSetup(service, backTo);
    return false;
  }

  if (await hasSession(service)) {
    return true;
  }

  await doLogin(service, backTo);
  return hasSession(service);
}

async function doLogin(service: Service, backTo: string) {
  setStatus(`a abrir a autorização de ${fill(service)} no teu browser…`);
  try {
    setStatus(await invoke<string>("sign_in", { service }));
    await afterLogin(service);
  } catch (error) {
    const message = String(error);
    if (message.startsWith("CONFIG_MISSING:")) {
      await showSetup(service, backTo);
      return;
    }
    // login recusado ou janela fechada: volta ao passo anterior
    setStatus(`autorização não iniciada: ${message}`);
    show(backTo);
  }
}

/** Ecrã de configuração inicial: pede as credenciais OAuth do serviço. */
async function showSetup(service: Service, backTo: string) {
  setupService = service;
  setupBackTo = backTo;
  const label = fill(service);

  document.querySelector("#setup-service")!.textContent = label;
  document.querySelector("#setup-provider")!.textContent = label;
  document.querySelector<HTMLElement>("#setup-youtube-guide")!.hidden =
    service !== "youtube";
  document.querySelector<HTMLElement>("#setup-spotify-guide")!.hidden =
    service !== "spotify";
  document.querySelector<HTMLInputElement>("#setup-client-id")!.value = "";
  document.querySelector<HTMLInputElement>("#setup-client-secret")!.value = "";

  const error = document.querySelector<HTMLElement>("#setup-error")!;
  error.hidden = true;
  error.textContent = "";

  show("step-setup");
  setStatus(`configuração necessária para ${label}`);

  const redirect = document.querySelector("#setup-redirect")!;
  redirect.textContent = "…";
  try {
    const status = await invoke<ConfigStatus>("config_status", { service });
    redirect.textContent = status.redirect_uri;
  } catch {
    redirect.textContent = "(ver README)";
  }
}

async function afterLogin(service: Service) {
  if (service === wizard.source) {
    await showSourcePlaylists(service);
  } else {
    await showTargetStep();
  }
}

async function showSourcePlaylists(service: Service) {
  show("step-source-playlists");
  setStatus("a ler playlists…");
  const list = document.querySelector<HTMLUListElement>("#source-playlists")!;
  try {
    const playlists = await invoke<Playlist[]>("list_playlists", {
      service: wizard.source!,
    });
    renderPlaylistChoice(list, service, playlists, (playlist) => {
      wizard.playlist = playlist;
      show("step-destination");
    });
    setStatus(`${playlists.length} playlists encontradas`);
  } catch (error) {
    setStatus(`não foi possível ler playlists: ${error}`);
    show("step-login");
  }
}

async function showTargetStep() {
  show("step-target");
  const existing = document.querySelector<HTMLUListElement>("#target-playlists")!;
  existing.hidden = true;
  setStatus("autorizado. Decide como escrever no destino.");
}

async function showExistingTargets(service: Service) {
  const list = document.querySelector<HTMLUListElement>("#target-playlists")!;
  list.hidden = false;
  setStatus("a ler playlists do destino…");
  try {
    const playlists = await invoke<Playlist[]>("list_playlists", {
      service: wizard.destination!,
    });
    renderPlaylistChoice(list, service, playlists, (playlist) => {
      wizard.target = playlist;
      wizard.targetPlaylistId = playlist.id;
      show("step-run");
    });
    setStatus(`${playlists.length} playlists no destino`);
  } catch (error) {
    setStatus(`não foi possível ler as playlists do destino: ${error}`);
  }
}

async function runTransfer() {
  show("step-run");
  const result = document.querySelector("#result")!;
  const progress = document.querySelector("#progress")!;
  const simulate = document.querySelector<HTMLInputElement>("#dry-run")!.checked;
  progress.textContent = "";
  result.textContent = simulate ? "a simular…" : "a transferir…";

  // progresso ao vivo, faixa a faixa
  const channel = new Channel<Progress>();
  channel.onmessage = (event) => {
    progress.textContent = `${event.done}/${event.total} — ${event.title}`;
  };

  try {
    const summary = await invoke<TransferResult>("transfer_playlist", {
      source: wizard.source,
      playlistId: wizard.playlist!.id,
      destination: wizard.destination,
      // `null` = o backend cria playlist nova com o nome da origem
      targetPlaylistId: wizard.targetPlaylistId ?? null,
      dryRun: simulate,
      onProgress: channel,
    });

    const target = wizard.target?.title ?? "playlist nova";
    const verb = simulate ? "seriam adicionadas" : "adicionadas";
    const parts = [
      `${summary.added.length} ${verb} em ${target}`,
      summary.skipped.length
        ? `${summary.skipped.length} já lá estavam`
        : "",
      summary.failed.length
        ? `${summary.failed.length} falhadas: ${summary.failed.join("; ")}`
        : "",
    ].filter(Boolean);
    result.textContent = parts.join(", ");
    setStatus(simulate ? "simulação concluída" : "transferência concluída");
  } catch (error) {
    result.textContent = `transferência falhou: ${error}`;
    setStatus("transferência falhou");
  }
}

function restart() {
  delete wizard.source;
  delete wizard.destination;
  delete wizard.playlist;
  delete wizard.target;
  delete wizard.targetPlaylistId;
  document.querySelector("#target-playlists")!.innerHTML = "";
  document.querySelector("#result")!.textContent = "";
  show("step-source");
  setStatus("pronto");
}

window.addEventListener("DOMContentLoaded", () => {
  // passo 1
  for (const el of document.querySelectorAll<HTMLButtonElement>("[data-service]")) {
    el.addEventListener("click", async () => {
      wizard.source = el.dataset.service as Service;
      document.querySelector<HTMLElement>("#login-service")!.textContent =
        fill(wizard.source);
      await ensureLogin(wizard.source);
    });
  }

  // passo 4: escolher o destino também redireciona para a autorização
  for (const el of document.querySelectorAll<HTMLButtonElement>("[data-destination]")) {
    el.addEventListener("click", async () => {
      wizard.destination = el.dataset.destination as Service;
      delete wizard.target;
      delete wizard.targetPlaylistId;

      document.querySelector<HTMLElement>(
        "#destination-login-service",
      )!.textContent = fill(wizard.destination);

      await ensureLogin(wizard.destination);
    });
  }

  document.querySelector("#do-login")!.addEventListener("click", () =>
    doLogin(wizard.source!, "step-source"),
  );
  document.querySelector("#do-destination-login")!.addEventListener("click", () =>
    doLogin(wizard.destination!, "step-destination"),
  );

  // configuração inicial: guarda as chaves no keyring e abre logo a autorização
  document.querySelector("#setup-form")!.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (!setupService) return;

    const error = document.querySelector<HTMLElement>("#setup-error")!;
    error.hidden = true;

    try {
      await invoke("save_config", {
        service: setupService,
        clientId: document.querySelector<HTMLInputElement>("#setup-client-id")!.value,
        clientSecret: document.querySelector<HTMLInputElement>("#setup-client-secret")!.value,
      });
      await doLogin(setupService, setupBackTo);
    } catch (e) {
      error.textContent = String(e);
      error.hidden = false;
    }
  });
  document.querySelector("#setup-cancel")!.addEventListener("click", () =>
    show(setupBackTo),
  );
  for (const el of document.querySelectorAll<HTMLAnchorElement>("[data-open-url]")) {
    el.addEventListener("click", (event) => {
      event.preventDefault();
      void openUrl(el.dataset.openUrl!);
    });
  }

  document.querySelector("#reload-source-playlists")!.addEventListener("click", () =>
    showSourcePlaylists(wizard.source!),
  );
  document.querySelector("#target-new")!.addEventListener("click", () => {
    delete wizard.target;
    delete wizard.targetPlaylistId;
    show("step-run");
  });
  document.querySelector("#target-old")!.addEventListener("click", () =>
    showExistingTargets(wizard.destination!),
  );
  document.querySelector("#run")!.addEventListener("click", runTransfer);
  document.querySelector("#restart")!.addEventListener("click", restart);

  show("step-source");
});