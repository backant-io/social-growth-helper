import { inTauri } from "./api";
import type { UnknownResult } from "./types";

export interface PublishResultApi {
  isOnX(draftId: string, link: string): Promise<void>;
  isNotOnX(draftId: string): Promise<void>;
}

async function tell(command: string, args: Record<string, unknown>): Promise<void> {
  if (!inTauri()) return;
  const { invoke } = await import("@tauri-apps/api/core");
  try {
    await invoke<void>(command, args);
  } catch (e) {
    throw new Error(e instanceof Error ? e.message : String(e));
  }
}

export const publishResultApi: PublishResultApi = {
  isOnX: (draftId, link) => tell("publish_is_on_x", { draftId, link: link.trim() || null }),
  isNotOnX: (draftId) => tell("publish_is_not_on_x", { draftId }),
};

export function unknownResultWords(result: UnknownResult, draftId: string): { question: string; notOnX: string } {
  return result.draft_id === draftId
    ? { question: "Not confirmed yet. Is it on X?", notOnX: "It is not on X, post again" }
    : { question: `The same text in ${result.what} is not confirmed yet. Is it on X?`, notOnX: "It is not on X" };
}
