import { invoke } from "@tauri-apps/api/core";

async function checkBackend() {
  const el = document.querySelector("#backend-status");
  if (el) {
    el.textContent = await invoke("check_backend");
  }
}

window.addEventListener("DOMContentLoaded", checkBackend);