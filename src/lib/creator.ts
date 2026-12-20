import type { DraftStatus, FormatBlueprint, FormatCandidate } from "./types";

const URL_RE = /https?:\/\/\S+/g;
const LINK_WEIGHT = 23;

/** Characters X counts for a post: every link is 23, everything else one per character. */
export function postLength(text: string): number {
  let links = 0;
  const rest = text.replace(URL_RE, () => {
    links += 1;
    return "";
  });
  return Array.from(rest).length + links * LINK_WEIGHT;
}

export function slotKeys(skeleton: string): string[] {
  const keys: string[] = [];
  for (const m of skeleton.matchAll(/\{([a-z0-9_]+)\}/g)) if (!keys.includes(m[1])) keys.push(m[1]);
  return keys;
}

/** Fills `{slot}` placeholders; unfilled ones stay visible so nothing half-written reads as finished. */
export function fillSkeleton(skeleton: string, values: Record<string, string>): string {
  return skeleton.replace(/\{([a-z0-9_]+)\}/g, (all, key: string) => (values[key]?.trim() ? values[key].trim() : all));
}

export function readableSkeleton(skeleton: string, slots: Array<{ key: string; label: string }>): string {
  const labels = new Map(slots.map((s) => [s.key, s.label.trim() || s.key.replace(/_/g, " ")]));
  return skeleton
    .replace(/\{([a-z0-9_]+)\}/g, (_all, key: string) => labels.get(key) ?? key.replace(/_/g, " "))
    .replace(/[ \t]+\n/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

export function templateBody(format: { skeleton: string; slots: Array<{ key: string; label: string }>; example_texts?: string[] }): string {
  const example = format.example_texts?.find((t) => t.trim());
  if (example) return example.trim();
  return readableSkeleton(format.skeleton, format.slots);
}

export function hasPlaceholders(text: string): boolean {
  return /\{[a-z0-9_]+\}/.test(text);
}

export function percent(v: number | null): string {
  return v === null ? "n/a" : `${Math.round(v * 100)}%`;
}

/** One absolute path per line, tolerating quotes and file:// prefixes from a file manager. */
export function parsePaths(input: string): string[] {
  const seen = new Set<string>();
  for (const raw of input.split(/\r?\n/)) {
    let p = raw.trim().replace(/^['"]|['"]$/g, "");
    if (p.startsWith("file://")) p = decodeURIComponent(p.slice("file://".length));
    if (p) seen.add(p);
  }
  return [...seen];
}

export function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

const IMAGE_EXT = new Set(["png", "jpg", "jpeg", "webp"]);
const VIDEO_EXT = new Set(["mp4", "mov"]);

/** Mirrors `drafts.rs` media classification for calm UI labels. */
export function mediaKindFromPath(path: string): "image" | "gif" | "video" | "unknown" {
  const ext = (fileName(path).split(".").pop() ?? "").toLowerCase();
  if (ext === "gif") return "gif";
  if (VIDEO_EXT.has(ext)) return "video";
  if (IMAGE_EXT.has(ext)) return "image";
  return "unknown";
}

export function mediaKindLabel(kind: ReturnType<typeof mediaKindFromPath>): string {
  switch (kind) {
    case "gif":
      return "GIF";
    case "video":
      return "Video";
    case "image":
      return "Image";
    default:
      return "File";
  }
}

/** Short chip text: `GIF · chart.gif`. */
export function mediaChipLabel(path: string): string {
  const kind = mediaKindFromPath(path);
  const name = fileName(path);
  return kind === "unknown" ? name : `${mediaKindLabel(kind)} · ${name}`;
}

function countMediaKinds(paths: string[]): { images: number; gifs: number; videos: number } {
  let images = 0;
  let gifs = 0;
  let videos = 0;
  for (const p of paths) {
    switch (mediaKindFromPath(p)) {
      case "gif":
        gifs += 1;
        break;
      case "video":
        videos += 1;
        break;
      case "image":
        images += 1;
        break;
      default:
        break;
    }
  }
  return { images, gifs, videos };
}

/** One calm confirm line, e.g. `With 1 GIF` or `With 2 images and a video`. */
export function postConfirmMediaLine(paths: string[]): string | null {
  if (!paths.length) return null;
  const { images, gifs, videos } = countMediaKinds(paths);
  const parts: string[] = [];
  if (gifs) parts.push(gifs === 1 ? "1 GIF" : `${gifs} GIFs`);
  if (images) parts.push(images === 1 ? "1 image" : `${images} images`);
  if (videos) parts.push(videos === 1 ? "a video" : `${videos} videos`);
  if (!parts.length) {
    return paths.length === 1 ? "With 1 attachment" : `With ${paths.length} attachments`;
  }
  if (parts.length === 1) return `With ${parts[0]}`;
  if (parts.length === 2) return `With ${parts[0]} and ${parts[1]}`;
  return `With ${parts.slice(0, -1).join(", ")}, and ${parts[parts.length - 1]}`;
}

/** `accept` attribute for the browser fallback file input. */
export const COMPOSE_MEDIA_ACCEPT =
  "image/png,image/jpeg,image/webp,image/gif,video/mp4,video/quicktime,.png,.jpg,.jpeg,.webp,.gif,.mp4,.mov";

export function similarityNote(score: number | null, threshold: number): { tone: "ok" | "warn" | "none"; text: string } {
  if (score === null) return { tone: "none", text: "No source to compare against." };
  const pct = Math.round(score * 100);
  return score >= threshold
    ? { tone: "warn", text: `${pct}% overlap with the source post. Rewrite in your own words.` }
    : { tone: "ok", text: `${pct}% overlap with the source post. Original enough.` };
}

const STATUS_TEXT: Record<DraftStatus, string> = {
  variant: "Variant",
  draft: "Draft",
  publishing: "Checking…",
  published: "Posted",
  failed: "Didn't post",
  unconfirmed: "Not confirmed yet",
  discarded: "Discarded",
};

export function statusLabel(s: DraftStatus): string {
  return STATUS_TEXT[s];
}

export function canEdit(s: DraftStatus): boolean {
  return s === "variant" || s === "draft" || s === "failed";
}

export function canQueue(s: DraftStatus): boolean {
  return s === "variant" || s === "draft" || s === "failed";
}

export function canSave(s: DraftStatus): boolean {
  return s === "variant" || s === "draft" || s === "failed";
}

/** Local datetime-local value ↔ RFC3339 UTC for the post queue. Empty means "next to post". */
export function scheduleToLocalInput(iso: string | null | undefined): string {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function scheduleFromLocalInput(value: string): string | null {
  const v = value.trim();
  if (!v) return null;
  const d = new Date(v);
  if (Number.isNaN(d.getTime())) return null;
  return d.toISOString().replace(/\.\d{3}Z$/, "Z");
}

/** Local hour label for Best time suggestions (0–23). */
export function bestTimeHourLabel(hour: number): string {
  const v = ((hour % 24) + 24) % 24;
  if (v === 0) return "midnight";
  if (v === 12) return "noon";
  return v < 12 ? `${v} am` : `${v - 12} pm`;
}

/** One calm line listing peak hours. Returns null when there is nothing honest to say. */
export function bestTimeSummary(hours: Array<{ hour: number }>): string | null {
  if (!hours.length) return null;
  const labels = hours.map((h) => bestTimeHourLabel(h.hour));
  if (labels.length === 1) return `Around ${labels[0]}`;
  if (labels.length === 2) return `Around ${labels[0]} and ${labels[1]}`;
  return `Around ${labels.slice(0, -1).join(", ")}, and ${labels[labels.length - 1]}`;
}

/** Calm one-line label for a queue slot. */
export function queueWhenLabel(scheduledFor: string | null | undefined, now = new Date()): string {
  if (!scheduledFor) return "Next";
  const d = new Date(scheduledFor);
  if (Number.isNaN(d.getTime())) return "Next";
  const sameDay = d.toDateString() === now.toDateString();
  const time = d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  if (sameDay) return time;
  const day = d.toLocaleDateString(undefined, { month: "short", day: "numeric" });
  return `${day}, ${time}`;
}

export const DEFAULT_THREAD_DELAY_SEC = 60;
export const MAX_THREAD_DELAY_SEC = 3600;

/** Spaced schedule slots for a thread: first is Next (null), later are now + index × delay. */
export function spacedThreadSchedules(count: number, delaySec: number, now = new Date()): (string | null)[] {
  const delay = Math.max(0, Math.min(MAX_THREAD_DELAY_SEC, Math.floor(delaySec)));
  const base = Math.floor(now.getTime() / 1000);
  return Array.from({ length: Math.max(0, count) }, (_, i) => {
    if (i === 0 || delay === 0) return null;
    return new Date((base + i * delay) * 1000).toISOString().replace(/\.\d{3}Z$/, "Z");
  });
}

/** Seconds still to wait before the next thread part may be confirmed. */
export function threadWaitRemaining(previousPublishedAt: string | null | undefined, delaySec: number, now = new Date()): number {
  const delay = Math.max(0, Math.floor(delaySec));
  if (!delay || !previousPublishedAt) return 0;
  const prev = Date.parse(previousPublishedAt);
  if (Number.isNaN(prev)) return 0;
  const readyAt = prev + delay * 1000;
  const left = Math.ceil((readyAt - now.getTime()) / 1000);
  return left > 0 ? left : 0;
}

/** Display helper: 90 → "90 sec", 120 → "2 min". */
export function formatThreadDelay(sec: number): string {
  const n = Math.max(0, Math.floor(sec));
  if (n === 0) return "off";
  if (n % 60 === 0 && n >= 60) return `${n / 60} min`;
  return `${n} sec`;
}

export function blankBlueprint(): FormatBlueprint {
  return { name: "", archetype: "other", hook_formula: "", structural_pattern: "", skeleton: "", slots: [], media_hint: "" };
}

/** Slots that match the skeleton's placeholders, keeping labels the user already wrote. */
export function syncSlots(skeleton: string, existing: FormatBlueprint["slots"]): FormatBlueprint["slots"] {
  return slotKeys(skeleton).map((key) => existing.find((s) => s.key === key) ?? { key, label: key.replace(/_/g, " "), hint: "" });
}

export interface Insight {
  label: string;
  value: string;
}

const ratio = (n: number, d: number) => (d > 0 ? n / d : null);

/** The numbers that explain why a post took off, only those the data supports. */
export function candidateInsights(c: Pick<FormatCandidate, "metrics" | "author_followers" | "virality_score">): Insight[] {
  const { likes, reposts, replies, bookmarks, views } = c.metrics;
  const out: Insight[] = [{ label: "Virality", value: String(Math.round(c.virality_score)) }];
  const reach = views != null && c.author_followers ? ratio(views, c.author_followers) : null;
  if (reach !== null) out.push({ label: "Reach", value: `${reach >= 10 ? Math.round(reach) : reach.toFixed(1)}x followers` });
  const engagement = views ? ratio(likes + reposts + replies + bookmarks, views) : null;
  if (engagement !== null) out.push({ label: "Engagement", value: `${(engagement * 100).toFixed(engagement >= 0.1 ? 0 : 1)}%` });
  const saves = ratio(bookmarks, likes);
  if (saves !== null) out.push({ label: "Saves per like", value: `${Math.round(saves * 100)}%` });
  return out;
}

/** Permalink of a post. A missing or odd handle falls back to `/i/status/<id>`, which X resolves itself. */
export function xPostUrl(handle: string, id: string): string {
  const status = id.trim();
  if (!/^\d{1,25}$/.test(status)) return "";
  const h = handle.trim().replace(/^@+/, "");
  return /^[A-Za-z0-9_]{1,15}$/.test(h) ? `https://x.com/${h}/status/${status}` : `https://x.com/i/status/${status}`;
}
