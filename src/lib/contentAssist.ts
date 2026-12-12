import type { AssistKind, Generated, OgcDraft } from "./types";

/** Quiet labels shown next to Generate on Compose. */
export const ASSIST_LABELS: Record<AssistKind, string> = {
  hooks: "Hook ideas",
  thread_outline: "Thread outline",
  rewrite: "Edit assist",
};

/** Assist only creates editable drafts. Publishing still needs Post → confirm. */
export function isEditableAssistDraft(d: Pick<OgcDraft, "status" | "published_at" | "user_approved_at" | "published_url">): boolean {
  if (d.status !== "variant" && d.status !== "draft") return false;
  return d.published_at == null && d.user_approved_at == null && d.published_url == null;
}

export function assistProducesEditableDraftsOnly(g: Generated): boolean {
  return g.drafts.length > 0 && g.drafts.every(isEditableAssistDraft);
}
