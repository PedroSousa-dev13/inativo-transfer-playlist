import { invoke } from "@tauri-apps/api/core";

interface Playlist {
  id: string;
  title: string;
}

interface TransferResult {
  added: string[];
  failed: string[];
}

type Service = "youtube" | "spotify";

function setStatus(text: string) {
  const el = document.querySelector("#backend-status");
  if (el) el.textContent = text;
}

function renderPlaylists(
  containerId: string,
  service: Service,
  playlists: Playlist[],
) {
  const list = document.querySelector<HTMLUListElement>(`#${containerId}`);
  if (!list) return;

  list.replaceChildren(
    ...playlists.map((playlist) => {
      const item = document.createElement("li");

      const button = document.createElement("button");
      button.type = "button";
      button.textContent =
        service === "youtube" ? "→ Spotify" : "→ YouTube";
      button.addEventListener("click", () =>
        transferPlaylist(service, playlist.id, playlist.title),
      );

      const label = document.createElement("span");
      label.textContent = `${playlist.title} (${playlist.id}) `;

      item.append(label, button);
      return item;
    }),
  );
}

async function signIn(service: Service) {
  setStatus(`a abrir a sessão de ${service}…`);
  try {
    setStatus(await invoke<string>(`${service}_sign_in`));
  } catch (error) {
    setStatus(`sessão falhou: ${error}`);
  }
}

async function listPlaylists(service: Service) {
  setStatus(`a ler playlists de ${service}…`);
  const containerId = service === "youtube" ? "youtube-playlists" : "spotify-playlists";
  try {
    renderPlaylists(
      containerId,
      service,
      await invoke<Playlist[]>(`${service}_playlists`),
    );
    setStatus(`${document.querySelectorAll(`#${containerId} li`).length} playlists lidas`);
  } catch (error) {
    setStatus(`leitura falhou: ${error}`);
  }
}

async function transferPlaylist(service: Service, playlistId: string, title: string) {
  setStatus(`a transferir "${title}"…`);
  const command = service === "youtube" ? "transfer_playlist" : "transfer_playlist_back";
  try {
    const result = await invoke<TransferResult>(command, { playlistId });
    const failed = result.failed.join("; ");
    setStatus(
      `${result.added.length} adicionadas, ${result.failed.length} falhadas${failed ? `: ${failed}` : ""}`,
    );
  } catch (error) {
    setStatus(`transferência falhou: ${error}`);
  }
}

window.addEventListener("DOMContentLoaded", () => {
  document.querySelector("#sign-in-youtube")?.addEventListener("click", () => signIn("youtube"));
  document.querySelector("#sign-in-spotify")?.addEventListener("click", () => signIn("spotify"));
  document.querySelector("#list-youtube")?.addEventListener("click", () => listPlaylists("youtube"));
  document.querySelector("#list-spotify")?.addEventListener("click", () => listPlaylists("spotify"));
});