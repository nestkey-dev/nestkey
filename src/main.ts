import { invoke } from "@tauri-apps/api/core";

interface Summary {
  version: string;
  records: number;
}

async function refresh() {
  try {
    const s = (await invoke("vault_summary")) as Summary;
    const v = document.querySelector<HTMLSpanElement>("#version");
    const r = document.querySelector<HTMLSpanElement>("#records");
    if (v) v.textContent = s.version;
    if (r) r.textContent = String(s.records);
  } catch (e) {
    console.error(e);
  }
}

window.addEventListener("DOMContentLoaded", () => {
  refresh();
  document.querySelector("#refresh")?.addEventListener("click", refresh);
});
