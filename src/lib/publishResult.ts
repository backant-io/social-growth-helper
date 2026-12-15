import { inTauri } from "./api";
import { refreshNeedsAnswer } from "./needsAnswer";
import type { UnknownResult } from "./types";

export interface PublishResultApi {
  isOnX(draftId: string, link: string): Promise<void>;
  isNotOnX(draftId: string): Promise<void>;
}

async function call(command: string, args: Record<string, unknown>): Promise<void> {
  if (!inTauri()) return;
  const { invoke } = await import("@tauri-apps/api/core");
  try {
    await invoke<void>(command, args);
  } catch (e) {
    throw new Error(e instanceof Error ? e.message : String(e));
  } finally {
    await refreshNeedsAnswer();
  }
}

export const publishResultApi: PublishResultApi = {
  isOnX: (draftId, link) => call("publish_is_on_x", { draftId, link: link.trim() || null }),
  isNotOnX: (draftId) => call("publish_is_not_on_x", { draftId }),
};

export function unknownResultWords(result: UnknownResult, draftId: string): { question: string; notOnX: string | null } {
  const own = result.draft_id === draftId;
  const deny = own ? "It is not on X, post again" : "It is not on X";
  const question = own
    ? `Not confirmed yet. ${result.text_known ? "" : "The text can be different from the text on X. "}Is it on X?`
    : `The same text in ${result.what} is not confirmed yet. ${result.can_deny ? "Is it on X?" : "Answer it there first."}`;
  return { question, notOnX: result.can_deny ? deny : null };
}
