import { check } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { inTauri } from "./api";

export type UpdateStatus =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "up-to-date" }
  | { kind: "available"; version: string; notes: string | null }
  | { kind: "downloading"; version: string }
  | { kind: "ready"; version: string }
  | { kind: "error"; message: string };

/** Quiet check used on startup and from Settings. Returns null when not in the desktop app. */
export async function checkForAppUpdate(): Promise<UpdateStatus> {
  if (!inTauri()) return { kind: "idle" };
  try {
    const update = await check();
    if (!update) return { kind: "up-to-date" };
    return {
      kind: "available",
      version: update.version,
      notes: update.body ?? null,
    };
  } catch (e) {
    const message = e instanceof Error ? e.message : String(e);
    // No release yet / offline — keep calm, not a hard failure for day-to-day use.
    if (/not found|404|failed to fetch|error sending request|no release|valid release json/i.test(message)) {
      return { kind: "up-to-date" };
    }
    return { kind: "error", message };
  }
}

/** Download the pending update and relaunch into it. */
export async function installAppUpdate(): Promise<UpdateStatus> {
  if (!inTauri()) return { kind: "idle" };
  try {
    const update = await check();
    if (!update) return { kind: "up-to-date" };
    await update.downloadAndInstall();
    await relaunch();
    return { kind: "ready", version: update.version };
  } catch (e) {
    return { kind: "error", message: e instanceof Error ? e.message : String(e) };
  }
}
