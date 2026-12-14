import { inTauri } from "./api";
import { COMPOSE_MEDIA_ACCEPT } from "./creator";

async function pickViaTauri(): Promise<string[]> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<string[]>("creator_pick_media_files");
}

/** Browser preview: absolute paths are not available; names are enough for the mock backend. */
function pickViaBrowserInput(): Promise<string[]> {
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = COMPOSE_MEDIA_ACCEPT;
    input.multiple = true;
    input.style.display = "none";
    const finish = (paths: string[]) => {
      input.remove();
      resolve(paths);
    };
    input.addEventListener("change", () => {
      const paths = [...(input.files ?? [])].map((f) => f.name);
      finish(paths);
    });
    input.addEventListener("cancel", () => finish([]));
    document.body.appendChild(input);
    input.click();
  });
}

/** Opens a native picker in the desktop app; browser preview uses a hidden file input. */
export async function pickComposeMediaFiles(): Promise<string[]> {
  if (inTauri()) return pickViaTauri();
  return pickViaBrowserInput();
}