import { invoke } from "@tauri-apps/api/core";

interface Playlist {
  id: string;
  title: string;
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
      item.textContent = `${playlist.title} (${playlist.id})`;
      return item;
    }),
  );
}

async function checkBackend() {
  try {
    setStatus(await invoke<string>("check_backend"));
  } catch (error) {
    setStatus(`backend não respondeu: ${error}`);
  }
}

async function signIn() {
  setStatus("a abrir a janela de sessão do YouTube…");
  try {
    setStatus(await invoke<string>("youtube_sign_in"));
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

window.addEventListener("DOMContentLoaded", () => {
  document.querySelector("#sign-in")?.addEventListener("click", signIn);
  document.querySelector("#list")?.addEventListener("click", listPlaylists);
  checkBackend();
});