import type { CreatorApi } from "./creatorApi";
import { refreshNeedsAnswer } from "./needsAnswer";
import type { OgcDraft } from "./types";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));

export async function publishOwnPost(api: Pick<CreatorApi, "publish" | "drafts">, draft: OgcDraft): Promise<{ draft: OgcDraft; error: string | null }> {
  try {
    return { draft: await api.publish(draft.id, draft.edited_text, draft.media_paths), error: null };
  } catch (e) {
    const stored = await api.drafts().catch((): OgcDraft[] => []);
    return { draft: stored.find((d) => d.id === draft.id) ?? draft, error: reason(e) };
  } finally {
    await refreshNeedsAnswer();
  }
}
