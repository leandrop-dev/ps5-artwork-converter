// App shell: tabs, file drops and the export bar.
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { setupAudio } from "./audio";
import { setupImages } from "./image";
import { $, setStatus } from "./ui";

const use = {
  icon: $<HTMLInputElement>("#use-icon"),
  background: $<HTMLInputElement>("#use-background"),
  audio: $<HTMLInputElement>("#use-audio"),
};
const convert = $<HTMLButtonElement>("#export");
const status = $("#export-status");
let outputDir: string | null = null;
let paramJson: string | null = null;
let busy = false;

function refresh() {
  convert.disabled = busy || !outputDir || !Object.values(use).some((box) => box.checked);
}

function include(box: HTMLInputElement) {
  box.disabled = false;
  box.checked = true;
  refresh();
}

const images = setupImages((target) => include(use[target]));
const audio = setupAudio(() => include(use.audio));

function showTab(name: string) {
  for (const button of document.querySelectorAll<HTMLButtonElement>(".tab")) {
    button.classList.toggle("active", button.dataset.tab === name);
  }
  $("#tab-image").hidden = name !== "image";
  $("#tab-audio").hidden = name !== "audio";
  if (name !== "audio") audio.stop();
}
for (const button of document.querySelectorAll<HTMLButtonElement>(".tab")) {
  button.addEventListener("click", () => showTab(button.dataset.tab!));
}

getCurrentWebview().onDragDropEvent(({ payload }) => {
  if (payload.type !== "drop" || payload.paths.length === 0) return;
  const path = payload.paths[0];
  const isAudio = /\.(mp3|flac|wav|m4a|aac|ogg|mp4)$/i.test(path);
  showTab(isAudio ? "audio" : "image");
  (isAudio ? audio : images).load(path);
});

for (const box of Object.values(use)) box.addEventListener("change", refresh);

$("#choose-dir").addEventListener("click", async () => {
  const path = await open({ directory: true });
  if (!path) return;
  outputDir = path;
  $("#dir-name").textContent = path;
  $("#dir-name").title = path;
  $("#open-dir").hidden = true;
  refresh();
});

$("#choose-param").addEventListener("click", async () => {
  // Cancelling the dialog clears a previous choice.
  paramJson = await open({ filters: [{ name: "param.json", extensions: ["json"] }] });
  $("#param-name").textContent = paramJson ?? "";
  $("#param-name").title = paramJson ?? "";
});

$("#open-dir").addEventListener("click", () => {
  invoke("open_folder", { path: outputDir }).catch((error) => setStatus(status, String(error), true));
});

convert.addEventListener("click", async () => {
  busy = true;
  refresh();
  audio.stop();
  setStatus(status, "Converting…");
  try {
    const result = await invoke<{ files: string[]; lufs: number | null }>("export", {
      request: {
        dir: outputDir,
        icon: use.icon.checked ? images.settings("icon") : null,
        background: use.background.checked ? images.settings("background") : null,
        audio: use.audio.checked ? audio.settings() : null,
        paramJson: use.audio.checked ? paramJson : null,
      },
    });
    let message = `Wrote ${result.files.join(", ")}.`;
    if (result.lufs !== null && !paramJson) {
      message += `\nIn param.json, set "loudnessSnd0": "${result.lufs.toFixed(2)}" under "pubtools".`;
    }
    message += "\nThe console caches home-screen art, so restart it after copying the files.";
    setStatus(status, message);
    $("#open-dir").hidden = false;
  } catch (error) {
    setStatus(status, String(error), true);
  } finally {
    busy = false;
    refresh();
  }
});
