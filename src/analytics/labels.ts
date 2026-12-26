import type { CoveredDays, WidgetSpec } from "./types";

const FIELD_LABELS: Record<string, string> = {
  actions_bundle: "post type",
  draft_kind: "post type",
  timing_bucket: "age of the post",
  reply_delay_minutes: "minutes after the post",
  follower_tier: "followers of the author",
  author_followers: "followers of the author",
  edit_distance: "characters changed by you",
  model_family: "AI model",
  model_used: "AI model",
  viral_format_name: "template",
  archetype: "style",
  is_external: "posted outside the app",
  post_text: "post",
  platform_post_id: "post",
  context_author: "in reply to",
  context_text: "original post",
  observed_win_rate: "win rate of others",
  personal_win_rate: "your win rate",
  follower_delta: "follower change",
  tier: "result",
};

const KIND_LABELS: Record<string, string> = {
  reply: "Reply",
  "reply-only": "Reply",
  "like+reply": "Reply with a like",
  quote: "Quote",
  ogc: "Post",
  thread_part: "Later part of a thread",
  external: "Posted outside the app",
  other: "Other",
};

const VALUE_LABELS: Record<string, Record<string, string>> = {
  draft_kind: KIND_LABELS,
  actions_bundle: KIND_LABELS,
  model_family: { External: KIND_LABELS.external },
  viral_format_name: { None: "No template" },
  archetype: { none: "—" },
  timing_bucket: { unknown: "Unknown" },
  follower_tier: { unknown: "Unknown" },
  tier: { winner: "Best", flop: "Weakest", middle: "Middle" },
};

const AGGREGATE_LABELS: Record<string, string> = { avg: "average ", min: "lowest ", max: "highest " };
const DAY_MS = 86_400_000;

export function sentenceCase(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

export function fieldLabel(column: string): string {
  return FIELD_LABELS[column] ?? column.replace(/_/g, " ");
}

function metricOf(spec: WidgetSpec, field: string) {
  return spec.metrics.find((metric) => metric.alias === field);
}

export function unitLabel(spec: WidgetSpec, field: string): string {
  const metric = metricOf(spec, field);
  return metric?.agg === "count" ? "posts" : fieldLabel(metric?.column ?? field);
}

export function measureLabel(spec: WidgetSpec, field: string): string {
  return `${AGGREGATE_LABELS[metricOf(spec, field)?.agg ?? ""] ?? ""}${unitLabel(spec, field)}`;
}

export function formatCompact(num: number): string {
  const abs = Math.abs(num);
  if (abs >= 999_950) return `${(num / 1_000_000).toFixed(1)}M`;
  if (abs >= 9_999.5) return `${(num / 1_000).toFixed(1)}K`;
  return num.toLocaleString(undefined, { maximumFractionDigits: abs < 10 ? 1 : 0 });
}

export function formatField(spec: WidgetSpec, field: string, value: unknown): string {
  if (value === null || value === undefined || value === "") return "—";
  const num = Number(value);
  if (Number.isNaN(num)) return String(value);
  const metric = metricOf(spec, field);
  if (metric?.agg === "count") return formatCompact(num);
  const column = metric?.column ?? field;
  if (column === "engagement_rate") return `${num.toFixed(2)}%`;
  if (column.endsWith("_win_rate")) return `${Math.round(num * 100)}%`;
  if (column === "follower_delta") return `${num > 0 ? "+" : ""}${formatCompact(num)}`;
  return formatCompact(column === "impressions" ? Math.round(num) : num);
}

export function startOf(label: string): number | null {
  const week = /^(\d{4})-W(\d{2})$/.exec(label);
  if (!week) return /^\d{4}-\d{2}-\d{2}$/.test(label) ? Date.parse(label) : null;
  const january = Date.UTC(Number(week[1]), 0, 1);
  const firstMonday = january + ((8 - new Date(january).getUTCDay()) % 7) * DAY_MS;
  return Math.max(january, firstMonday + (Number(week[2]) - 1) * 7 * DAY_MS);
}

export function dayLabel(time: number): string {
  return new Date(time).toLocaleDateString(undefined, { month: "short", day: "numeric", timeZone: "UTC" });
}

export function valueLabel(column: string, value: unknown): string {
  const text = String(value ?? "—");
  const known = VALUE_LABELS[column]?.[text];
  if (known) return known;
  const start = column === "day" || column === "week" ? startOf(text) : null;
  if (start !== null) return column === "week" ? `Week of ${dayLabel(start)}` : dayLabel(start);
  return column === "archetype" ? sentenceCase(text.replace(/_/g, " ")) : text;
}

function dateName(iso: string, now: number): string {
  const date = new Date(iso);
  const today = new Date(now);
  if (date.toDateString() === today.toDateString()) return "today";
  const year = date.getFullYear() === today.getFullYear() ? undefined : "numeric";
  return date.toLocaleDateString(undefined, { month: "short", day: "numeric", year });
}

export function onDay(iso: string, now: number = Date.now()): string {
  const name = dateName(iso, now);
  return name === "today" ? name : `on ${name}`;
}

export function coveredNote(covers: CoveredDays | null, now: number = Date.now()): string | null {
  if (!covers) return null;
  if (covers.since === null) return onDay(covers.until, now);
  const days = Math.max(1, Math.round((Date.parse(covers.until) - Date.parse(covers.since)) / DAY_MS));
  return `${days} ${days === 1 ? "day" : "days"} to ${dateName(covers.until, now)}`;
}
