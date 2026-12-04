import { invoke } from "@tauri-apps/api/core";

interface Playlist {
  id: string;
  title: string;
}

interface TransferResult {
  added: string[];
  failed: string[];
}

function setStatus(text: string) {
  const el = document.querySelector("#backend-status");
  if (el) el.textContent = text;
}

function renderPlaylists(playlists: Playlist[]) {
  const list = document.querySelector<HTMLUListElement>("#playlists");
  if (!list) return;

  list.replaceChildren(
    ...playlists.map((playlist) => {
      const item = document.createElement("li");

      const button = document.createElement("button");
      button.type = "button";
      button.textContent = "Transferir para o Spotify";
      button.addEventListener("click", () => transferPlaylist(playlist.id, playlist.title));

      const label = document.createElement("span");
      label.textContent = `${playlist.title} (${playlist.id}) `;

      item.append(label, button);
      return item;
    }),
  );
}

async function signIn(service: "youtube" | "spotify") {
  setStatus(`a abrir a sessão de ${service}…`);
  try {
    setStatus(await invoke<string>(`${service}_sign_in`));
  } catch (error) {
    setStatus(`sessão falhou: ${error}`);
  }
}

async function listPlaylists() {
  setStatus("a ler playlists do YouTube…");
  try {
    renderPlaylists(await invoke<Playlist[]>("youtube_playlists"));
    setStatus(`${document.querySelectorAll("#playlists li").length} playlists lidas`);
  } catch (error) {
    setStatus(`leitura falhou: ${error}`);
  }
}

async function transferPlaylist(playlistId: string, title: string) {
  setStatus(`a transferir "${title}"…`);
  try {
    const result = await invoke<TransferResult>("transfer_playlist", {
      playlistId,
    });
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
  document.querySelector("#list")?.addEventListener("click", listPlaylists);
});