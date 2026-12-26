export interface AutoDmSettings {
  enabled: boolean;
  daily_cap: number;
}

export const DEFAULT_AUTO_DM_SETTINGS: AutoDmSettings = {
  enabled: false,
  daily_cap: 5,
};

export const AUTO_DM_CONSENT_LINE =
  "Write only to people who wrote to you first, or who answered with a keyword that you gave. A like or a follow is not permission.";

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
  text: string | null;
}

export interface AutoDmQueueView {
  settings: AutoDmSettings;
  consent_line: string;
  confirmed_today: number;
  drafts: AutoDmDraft[];
  sent: AutoDmDraft[];
}

export interface AutoDmApi {
  settings(): Promise<AutoDmSettings>;
  saveSettings(s: AutoDmSettings): Promise<AutoDmSettings>;
  queue(): Promise<AutoDmQueueView>;
  suggest(input: SuggestInput): Promise<AutoDmDraft>;
  edit(id: string, text: string): Promise<AutoDmDraft>;
  discard(id: string): Promise<void>;
  send(id: string, expectedText: string): Promise<AutoDmDraft>;
  openMessagesOnX(): Promise<void>;
}

export function isPossiblyOnX({ status, user_approved_at }: Pick<AutoDmDraft, "status" | "user_approved_at">): boolean {
  return status === "failed" && user_approved_at !== null;
}

/** Calm one-liner under a DM draft. */
export function dmStatusLine(d: Pick<AutoDmDraft, "status" | "error_message">): string | null {
  switch (d.status) {
    case "sending":
      return "Sending…";
    case "sent":
      return "Sent";
    case "failed":
      return d.error_message?.trim() || "Didn't send";
    default:
      return null;
  }
}
