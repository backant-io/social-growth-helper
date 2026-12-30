import {
  AUTO_DM_CONSENT_LINE,
  DEFAULT_AUTO_DM_SETTINGS,
  isPossiblyOnX,
  type AutoDmApi,
  type AutoDmDraft,
  type AutoDmQueueView,
  type AutoDmSettings,
  type SuggestInput,
} from "./autoDm";

let settings: AutoDmSettings = { ...DEFAULT_AUTO_DM_SETTINGS };
let drafts: AutoDmDraft[] = [];
let seq = 0;

function id() {
  seq += 1;
  return `dm-${seq}`;
}

function editable(status: string) {
  return status === "draft" || status === "failed";
}

export function createMockAutoDm(): AutoDmApi {
  return {
    async settings() {
      return { ...settings };
    },
    async saveSettings(s) {
      if (s.daily_cap < 1 || s.daily_cap > 20) throw new Error("the messages per day must be between 1 and 20");
      settings = { enabled: !!s.enabled, daily_cap: s.daily_cap };
      return { ...settings };
    },
    async queue(): Promise<AutoDmQueueView> {
      return {
        settings: { ...settings },
        consent_line: AUTO_DM_CONSENT_LINE,
        confirmed_today: drafts.filter((d) => d.user_approved_at && ["sending", "sent"].includes(d.status)).length,
        drafts: drafts.filter((d) => editable(d.status)).map((d) => ({ ...d })),
        sent: drafts.filter((d) => d.status === "sent").map((d) => ({ ...d })),
      };
    },
    async suggest(input: SuggestInput) {
      if (!settings.enabled) throw new Error("Auto DM is off. Turn it on in Settings.");
      const handle = input.recipient_handle.trim().replace(/^@/, "");
      if (!/^[A-Za-z0-9_]{1,15}$/.test(handle)) throw new Error("enter a valid @handle");
      const asked = input.trigger_note.trim();
      if (!asked) throw new Error("Write what this person asked you. The app drafts messages only to people who wrote first.");
      const text = input.text ?? `${asked.replace(/^they asked/i, "You asked")}: do you want the short version or all of it?`;
      const d: AutoDmDraft = {
        id: id(),
        recipient_handle: handle,
        trigger_kind: input.trigger_kind || "prior_ask",
        trigger_note: asked,
        initial_text: text,
        edited_text: text,
        status: "draft",
        user_approved_at: null,
        sent_at: null,
        error_message: null,
        created_at: new Date().toISOString(),
      };
      drafts = [d, ...drafts];
      return { ...d };
    },
    async edit(draftId, text) {
      const d = drafts.find((x) => x.id === draftId);
      if (!d) throw new Error("DM draft not found");
      if (!editable(d.status)) throw new Error(`a ${d.status} DM cannot be edited`);
      const next = text.trim();
      if (!next) throw new Error("write something before saving");
      if (next !== d.edited_text && isPossiblyOnX(d)) throw new Error("This text is possibly on X already. Select Send first: the app looks in the chat.");
      d.edited_text = next;
      d.error_message = null;
      return { ...d };
    },
    async discard(draftId) {
      const d = drafts.find((x) => x.id === draftId);
      if (!d) throw new Error("DM draft not found");
      if (!editable(d.status)) throw new Error(`a ${d.status} DM cannot be discarded`);
      d.status = "discarded";
    },
    openMessagesOnX: async () => undefined,
    async send(draftId, expectedText) {
      if (!settings.enabled) throw new Error("Auto DM is off. Turn it on in Settings.");
      const d = drafts.find((x) => x.id === draftId);
      if (!d) throw new Error("DM draft not found");
      if (d.edited_text !== expectedText) {
        throw new Error("The text changed after the confirmation opened. Review it and confirm again.");
      }
      const used = drafts.filter((x) => x.user_approved_at && ["sending", "sent"].includes(x.status)).length;
      if (used >= settings.daily_cap) {
        throw new Error(`Daily DM cap reached (${used}/${settings.daily_cap}). Nothing else sends today.`);
      }
      if (!editable(d.status)) throw new Error(`a ${d.status} DM cannot be sent`);
      d.status = "sent";
      d.user_approved_at = new Date().toISOString();
      d.sent_at = d.user_approved_at;
      d.error_message = null;
      return { ...d };
    },
  };
}

/** Test helper: wipe in-memory mock state. */
export function resetMockAutoDm() {
  settings = { ...DEFAULT_AUTO_DM_SETTINGS };
  drafts = [];
  seq = 0;
}
