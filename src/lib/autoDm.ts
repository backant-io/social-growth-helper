import { inTauri } from "./api";
import { createMockAutoDm } from "./autoDmMock";

export interface AutoDmSettings {
  enabled: boolean;
  daily_cap: number;
}

export const DEFAULT_AUTO_DM_SETTINGS: AutoDmSettings = {
  enabled: false,
  daily_cap: 5,
};

export const AUTO_DM_CONSENT_LINE =
  "Only draft people who messaged you first or replied with a keyword you stated. Liking or following is not consent.";

export type AutoDmTriggerKind = "prior_ask" | "keyword_reply";

export interface AutoDmDraft {
  id: string;
  recipient_handle: string;
  trigger_kind: AutoDmTriggerKind | string;
  trigger_note: string;
  initial_text: string;
  edited_text: string;
  status: string;
  user_approved_at: string | null;
  sent_at: string | null;
  error_message: string | null;
  created_at: string;
}

export interface SuggestInput {
  recipient_handle: string;
  trigger_kind: AutoDmTriggerKind;
  trigger_note: string;
  text?: string | null;
}

export interface AutoDmQueueView {
  settings: AutoDmSettings;
  consent_line: string;
  confirmed_today: number;
  drafts: AutoDmDraft[];
}

export interface AutoDmApi {
  settings(): Promise<AutoDmSettings>;
  saveSettings(s: AutoDmSettings): Promise<AutoDmSettings>;
  queue(): Promise<AutoDmQueueView>;
  suggest(input: SuggestInput): Promise<AutoDmDraft>;
  edit(id: string, text: string): Promise<AutoDmDraft>;
  discard(id: string): Promise<void>;
  send(id: string, expectedText: string): Promise<AutoDmDraft>;
}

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
  send: (id, expectedText) => call("auto_dm_send", { id, expectedText }),
};

export function autoDmApi(): AutoDmApi {
  return inTauri() ? tauriApi : createMockAutoDm();
}

/** Calm one-liner under a DM draft. */
export function dmStatusLine(d: Pick<AutoDmDraft, "status" | "error_message">): string | null {
  switch (d.status) {
    case "sending":
      return "Confirming…";
    case "confirmed":
      return "Confirmed";
    case "sent":
      return "Sent";
    case "failed":
      return d.error_message?.trim() || "Didn't send";
    default:
      return null;
  }
}
