import { invoke } from "@tauri-apps/api/core";

interface Summary {
  version: string;
  records: number;
}

interface Entry {
  id: number;
  service: string;
  environment: string;
  account: string;
}

async function refresh() {
  try {
    const s = (await invoke("vault_summary")) as Summary;
    const v = document.querySelector<HTMLSpanElement>("#version");
    const r = document.querySelector<HTMLSpanElement>("#records");
    if (v) v.textContent = s.version;
    if (r) r.textContent = String(s.records);

    const entries = (await invoke("list_entries")) as Entry[];
    renderEntries(entries);
  } catch (e) {
    console.error(e);
  }
}

function renderEntries(entries: Entry[]) {
  const tbody = document.querySelector<HTMLTableSectionElement>("#entries");
  if (!tbody) return;
  tbody.innerHTML = "";
  for (const e of entries) {
    const tr = document.createElement("tr");
    for (const cell of [e.service, e.environment, e.account]) {
      const td = document.createElement("td");
      td.textContent = cell;
      tr.appendChild(td);
    }
    tbody.appendChild(tr);
  }
}

window.addEventListener("DOMContentLoaded", () => {
  refresh();
  document.querySelector("#refresh")?.addEventListener("click", refresh);
});
