import type { CreatorApi } from "./creatorApi";
import { errorText } from "./errors";
import { refreshNeedsAnswer } from "./needsAnswer";
import type { OgcDraft } from "./types";

type Publisher = Pick<CreatorApi, "publish" | "publishThread" | "drafts">;

export interface PublishOutcome {
  drafts: OgcDraft[];
  error: string | null;
}

function send(api: Publisher, drafts: OgcDraft[]): Promise<OgcDraft[]> {
  if (drafts.length === 1) return api.publish(drafts[0].id, drafts[0].edited_text, drafts[0].media_paths).then((draft) => [draft]);
  return api.publishThread(
    drafts.map((draft) => draft.id),
    drafts.map((draft) => draft.edited_text),
    drafts.map((draft) => draft.media_paths),
  );
}

export async function publishOwnPost(api: Publisher, drafts: OgcDraft[]): Promise<PublishOutcome> {
  try {
    return { drafts: await send(api, drafts), error: null };
  } catch (e) {
    const stored = await api.drafts(drafts.map(({ id }) => id)).catch((): OgcDraft[] => []);
    return { drafts: drafts.map((draft) => stored.find((other) => other.id === draft.id) ?? draft), error: errorText(e) };
  } finally {
    await refreshNeedsAnswer();
  }
}
