import { inTauri } from "./api";
import type { AutoDmApi } from "./autoDm";
import { createMockAutoDm } from "./autoDmMock";

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    throw new Error(typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e));
  }
}

const tauriApi: AutoDmApi = {
  settings: () => call("auto_dm_get_settings"),
  saveSettings: (settings) => call("auto_dm_save_settings", { settings }),
  queue: () => call("auto_dm_queue"),
  suggest: (input) => call("auto_dm_suggest", { input }),
  edit: (id, text) => call("auto_dm_edit", { id, text }),
  discard: (id) => call("auto_dm_discard", { id }),
  openMessagesOnX: () => call("auto_dm_open_x"),
  send: (id, expectedText) => call("auto_dm_send", { id, expectedText }),
};

let mockInstance: AutoDmApi | null = null;

export function autoDmApi(): AutoDmApi {
  if (inTauri()) return tauriApi;
  mockInstance ??= createMockAutoDm();
  return mockInstance;
}
