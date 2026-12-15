export type DraftStatus = "variant" | "draft" | "publishing" | "published" | "failed" | "unconfirmed" | "discarded";

export interface UnknownResult {
  draft_id: string;
  what: string;
  look_url: string;
  text_known: boolean;
  can_deny: boolean;
}

export interface OgcDraft {
  id: string;
  viral_format_id: string | null;
  batch_id: string | null;
  topic_seed: string;
  initial_text: string;
  edited_text: string;
  edit_distance: number;
  media_paths: string[];
  model_used: string;
  status: DraftStatus;
  similarity: number | null;
  published_url: string | null;
  error_message: string | null;
  user_approved_at: string | null;
  published_at: string | null;
  created_at: string;
  unknown_result?: UnknownResult | null;
}
