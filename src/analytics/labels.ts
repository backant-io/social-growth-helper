const FIELD_LABELS: Record<string, string> = {
  actions_bundle: "post type",
  draft_kind: "post type",
  timing_bucket: "age of the post",
  reply_delay_minutes: "minutes after the post",
  follower_tier: "followers of the author",
  author_followers: "followers of the author",
  edit_distance: "characters changed",
  model_family: "AI model",
  model_used: "AI model",
  viral_format_name: "template",
  archetype: "style",
  is_external: "posted outside the app",
  post_text: "post",
  context_author: "in reply to",
  context_text: "original post",
  engagement: "engagement rate",
  tier: "result",
};

const KIND_LABELS: Record<string, string> = {
  reply: "Reply",
  "reply-only": "Reply",
  "like+reply": "Reply with a like",
  quote: "Quote",
  ogc: "Post",
  external: "Posted outside the app",
  other: "Other",
};

const VALUE_LABELS: Record<string, Record<string, string>> = {
  draft_kind: KIND_LABELS,
  actions_bundle: KIND_LABELS,
  viral_format_name: { None: "No template" },
  archetype: { none: "—" },
  timing_bucket: { unknown: "Unknown" },
  follower_tier: { unknown: "Unknown" },
  tier: { winner: "Best", flop: "Weakest", middle: "Middle" },
};

export function sentenceCase(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

export function fieldLabel(column: string): string {
  const name = column.replace(/^avg_/, "");
  return FIELD_LABELS[name] ?? name.replace(/_/g, " ");
}

export function valueLabel(column: string, value: unknown): string {
  const text = String(value ?? "—");
  const known = VALUE_LABELS[column]?.[text];
  if (known) return known;
  return column === "archetype" ? sentenceCase(text.replace(/_/g, " ")) : text;
}
