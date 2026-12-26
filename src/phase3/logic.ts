import { SECTIONS } from "../components/sections";
import { homeOf, type Place, type SectionId } from "../lib/place";
import { postLength } from "../lib/postLength";
import type { ActionName, QueueItem, SessionParams, StepView } from "./types";

export const DURATION_PRESETS = [5, 10, 15, 30, 60];
export const POST_PRESETS = [25, 50, 100, 200];
export const MAX_CHARS = 280;
export const EXEC_ORDER: ActionName[] = ["like", "bookmark", "follow", "repost", "reply", "quote"];

export const ACTION_META: Record<ActionName, { label: string; done: string; undo: string | null; text: boolean }> = {
  like: { label: "Like", done: "Liked", undo: "Unlike", text: false },
  reply: { label: "Reply", done: "Replied", undo: null, text: true },
  repost: { label: "Repost", done: "Reposted", undo: "Undo repost", text: false },
  quote: { label: "Quote", done: "Quoted", undo: null, text: true },
  bookmark: { label: "Bookmark", done: "Bookmarked", undo: "Remove bookmark", text: false },
  follow: { label: "Follow", done: "Following", undo: "Unfollow", text: false },
};

export const ACTION_ORDER: ActionName[] = ["like", "reply", "repost", "quote", "bookmark", "follow"];

export function isTextAction(a: ActionName): boolean {
  return ACTION_META[a].text;
}

/** Mirrors the backend rule: at most one text action, fixed execution order. */
export function normalizeBundle(actions: ActionName[]): ActionName[] {
  const set = new Set(actions);
  if (set.has("reply") && set.has("quote")) set.delete("quote");
  return EXEC_ORDER.filter((a) => set.has(a));
}

export function toggleInBundle(actions: ActionName[], a: ActionName): ActionName[] {
  if (actions.includes(a)) return actions.filter((x) => x !== a);
  const next = actions.filter((x) => !(isTextAction(a) && isTextAction(x)));
  return normalizeBundle([...next, a]);
}

export type RepostChoice = "repost" | "quote";

/** The two entries X shows when the repost icon is pressed. */
export function repostMenuOptions(reposted: boolean): Array<{ id: RepostChoice; label: string }> {
  return [
    { id: "repost", label: reposted ? "Undo repost" : "Repost" },
    { id: "quote", label: "Quote" },
  ];
}

export interface PublishLine {
  text: string;
  /** The single follow-up action, if any. */
  action: "Try again" | null;
  reason?: string;
}

/** One short, calm line for a publish outcome. No advice about checking X: just what happened and one next step. */
export function replyInFlight(status: string | null | undefined): boolean {
  return status === "queued_for_publish" || status === "publishing";
}

export function waitsForReply({ draft_status }: Pick<QueueItem, "draft_status">): boolean {
  return draft_status !== "published" && !replyInFlight(draft_status);
}

export function publishLine(status: string | null | undefined, errorMessage?: string | null): PublishLine | null {
  if (status === "published") return { text: "Posted", action: null, ...(errorMessage ? { reason: errorMessage } : {}) };
  if (status === "queued_for_publish" || status === "publishing") return { text: "Checking…", action: null };
  if (status === "unconfirmed") return { text: "Not confirmed yet", action: null };
  if (status === "failed") return { text: "Didn't post", action: "Try again", ...(errorMessage ? { reason: errorMessage } : {}) };
  return null;
}

export function bundleText(actions: ActionName[]): ActionName | null {
  return actions.find(isTextAction) ?? null;
}

export function charInfo(text: string, max = MAX_CHARS) {
  const count = postLength(text);
  return { count, max, over: count > max, remaining: max - count };
}

export function editDistance(a: string, b: string): number {
  const x = [...a];
  const y = [...b];
  let prev = Array.from({ length: y.length + 1 }, (_, i) => i);
  for (let i = 1; i <= x.length; i++) {
    const cur = [i];
    for (let j = 1; j <= y.length; j++) {
      cur[j] = Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (x[i - 1] === y[j - 1] ? 0 : 1));
    }
    prev = cur;
  }
  return prev[y.length];
}

export function formatDuration(sec: number): string {
  if (sec < 60) return `${Math.round(sec)}s`;
  const m = Math.floor(sec / 60);
  const s = Math.round(sec % 60);
  if (m < 60) return s ? `${m}m ${s}s` : `${m}m`;
  const h = Math.floor(m / 60);
  return m % 60 ? `${h}h ${m % 60}m` : `${h}h`;
}

export function scoreTone(score: number): "high" | "mid" | "low" {
  return score >= 85 ? "high" : score >= 72 ? "mid" : "low";
}

/** "high_saves" / "3.4x-reach" -> "High saves" / "3.4x reach". */
export function factorLabel(flag: string): string {
  const t = flag.replace(/[_-]+/g, " ").trim();
  return t ? t.charAt(0).toUpperCase() + t.slice(1) : "";
}

/** The quiet line under a post: the score and, when known, the strongest signals behind it. */
export function scoreLine(score: number, flags: string[], maxFactors = 2): string {
  const factors = flags.map(factorLabel).filter(Boolean).slice(0, maxFactors);
  return [`Score ${Math.round(score)}`, ...factors].join(" · ");
}

export function compactCount(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(n >= 10_000_000 ? 0 : 1)}M`;
  if (n >= 1000) return `${(n / 1000).toFixed(n >= 10_000 ? 0 : 1)}K`;
  return String(n);
}

/** X-style age: "now", "5m", "3h", then "Nov 26" (adds the year when it is not the current one). */
export function relativeTime(iso: string | null, nowMs: number = Date.now()): string {
  if (!iso) return "";
  const t = Date.parse(iso);
  if (Number.isNaN(t)) return "";
  const sec = Math.max(0, Math.round((nowMs - t) / 1000));
  if (sec < 45) return "now";
  if (sec < 3600) return `${Math.max(1, Math.round(sec / 60))}m`;
  if (sec < 86_400) return `${Math.round(sec / 3600)}h`;
  const d = new Date(t);
  const month = d.toLocaleString("en-US", { month: "short", timeZone: "UTC" });
  const sameYear = d.getUTCFullYear() === new Date(nowMs).getUTCFullYear();
  return sameYear ? `${month} ${d.getUTCDate()}` : `${month} ${d.getUTCDate()}, ${d.getUTCFullYear()}`;
}

export function stepSummary(steps: StepView[]): { done: number; total: number; blocked: StepView | null } {
  return {
    done: steps.filter((s) => s.status === "done" || s.status === "skipped").length,
    total: steps.length,
    blocked: steps.find((s) => s.status === "failed" || s.status === "uncertain") ?? null,
  };
}

export const REASONS: Array<{ id: string; label: string }> = [
  { id: "off_topic", label: "Off topic" },
  { id: "low_quality", label: "Low quality" },
  { id: "not_my_voice", label: "Not my voice" },
  { id: "already_replied", label: "Already replied" },
  { id: "too_late", label: "Too late" },
  { id: "other", label: "Other" },
];

export interface Shortcut {
  keys: string;
  label: string;
}

export const SHORTCUTS: Shortcut[] = [
  { keys: "Cmd/Ctrl+K", label: "Find a page or an action" },
  { keys: "Cmd/Ctrl+1 to 8", label: "Open a page of the sidebar" },
  { keys: "Cmd/Ctrl+Enter", label: "Post, or send the reply that you edit" },
  { keys: "J / K", label: "Next or previous post in Scout" },
  { keys: "Enter", label: "Edit the reply of the selected post in Scout" },
  { keys: "D", label: "Skip the selected post in Scout" },
  { keys: "?", label: "Show this list" },
  { keys: "Esc", label: "Close a dialog" },
];

export interface KeyLike {
  key: string;
  metaKey?: boolean;
  ctrlKey?: boolean;
  shiftKey?: boolean;
  repeat?: boolean;
  target?: EventTarget | { tagName?: string; isContentEditable?: boolean } | null;
}

export type ShortcutAction = "palette" | "next" | "prev" | "dismiss" | "open" | "help";

function typing(target: KeyLike["target"]): boolean {
  const t = target as { tagName?: string; isContentEditable?: boolean } | null | undefined;
  const tag = (t?.tagName ?? "").toUpperCase();
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || !!t?.isContentEditable;
}

function isControl(target: KeyLike["target"]): boolean {
  const tag = target && "tagName" in target ? (target.tagName ?? "").toUpperCase() : "";
  return ["BUTTON", "A", "SUMMARY"].includes(tag);
}

export function isDialogOpen(): boolean {
  return document.querySelector("dialog[open]") !== null;
}

export function sectionShortcut(e: KeyLike): SectionId | null {
  if (!(e.metaKey || e.ctrlKey) || e.shiftKey || !/^[1-8]$/.test(e.key)) return null;
  return SECTIONS[Number(e.key) - 1].id;
}

/** Maps a key event to an app shortcut. Plain keys never fire while the user is typing. */
export function matchShortcut(e: KeyLike): ShortcutAction | null {
  const mod = !!(e.metaKey || e.ctrlKey);
  const k = e.key.toLowerCase();
  if (mod && k === "k") return "palette";
  if (mod || typing(e.target)) return null;
  if (k === "j") return "next";
  if (k === "k") return "prev";
  if (k === "d") return e.repeat ? null : "dismiss";
  if (e.key === "Enter") return isControl(e.target) ? null : "open";
  if (e.key === "?") return "help";
  return null;
}

export interface PaletteCommand {
  id: string;
  label: string;
  hint?: string;
  place?: Place;
}

export const APP_COMMANDS: PaletteCommand[] = [
  ...SECTIONS.map(({ id, label }, index) => ({ id: `go:${id}`, label: `Open ${label}`, hint: `Cmd/Ctrl+${index + 1}`, place: homeOf(id) })),
  { id: "scout:start", label: "Start a Scout session", place: { section: "scout", setup: true } },
  { id: "write:queue", label: "Open the queue", place: { section: "write", tab: "queue" } },
  { id: "write:drafts", label: "Open the drafts", place: { section: "write", tab: "drafts" } },
  { id: "inbox:messages", label: "Open messages", place: { section: "inbox", tab: "messages" } },
  { id: "discover:library", label: "Search posts for ideas", place: { section: "discover", tab: "library" } },
  { id: "analytics:worked", label: "See what worked", place: { section: "analytics", tab: "worked" } },
  { id: "settings:activity", label: "See the activity of the app", place: { section: "settings", tab: "activity" } },
  { id: "help", label: "Show the keyboard shortcuts", hint: "?" },
  { id: "tour", label: "Replay the tour" },
];

export function filterCommands(commands: PaletteCommand[], query: string): PaletteCommand[] {
  const q = query.trim().toLowerCase();
  if (!q) return commands;
  const parts = q.split(/\s+/);
  return commands.filter((c) => parts.every((p) => c.label.toLowerCase().includes(p)));
}

export interface SessionCounts {
  found: number;
  goal: number;
}

/**
 * Header counts for the live Scout session only. The queue holds every open post across sessions,
 * so it is filtered to `sessionId`; progress from a different session is ignored. A fresh session reports 0.
 */
export function sessionCounts(
  progress: { session_id: string; queued: number; target?: number | null } | null,
  queue: ReadonlyArray<{ session_id: string | null }>,
  sessionId: string | null,
  sessionTarget: number,
): SessionCounts {
  const live = progress && sessionId && progress.session_id === sessionId ? progress : null;
  const found = live ? live.queued : sessionId ? queue.filter((q) => q.session_id === sessionId).length : 0;
  return { found, goal: live?.target ?? sessionTarget };
}

export type ScoutFeed = "for_you" | "following" | "keywords" | "watchlist";

export const MAX_KEYWORDS = 20;
export const MAX_KEYWORD_CHARS = 80;

export function toScoutFeed(source: string | null | undefined): ScoutFeed {
  return source === "following" || source === "keywords" || source === "watchlist" ? source : "for_you";
}

/** Adds typed keywords (comma or newline separated) to the session list, skipping blanks and case-insensitive repeats. */
export function addKeywords(current: string[], typed: string): string[] {
  const out = [...current];
  for (const raw of typed.split(/[,\n]/)) {
    const k = raw.trim().replace(/\s+/g, " ").slice(0, MAX_KEYWORD_CHARS);
    if (!k || out.length >= MAX_KEYWORDS || out.some((o) => o.toLowerCase() === k.toLowerCase())) continue;
    out.push(k);
  }
  return out;
}

export function sameKeywords(a: string[], b: string[]): boolean {
  return a.length === b.length && a.every((k, i) => k.toLowerCase() === b[i].toLowerCase());
}

export const DEFAULT_TARGET = 20;
export const DEFAULT_THRESHOLD = 72;
const SESSION_SECONDS = 3600;

export function postsBudget(target: number): number {
  return Math.min(2000, Math.max(200, target * 20));
}

export function sessionParams(feed: ScoutFeed, target: number, threshold: number, keywords: string[]): SessionParams {
  return {
    feed_source: feed,
    max_duration_sec: SESSION_SECONDS,
    max_posts: postsBudget(target),
    stop_after_queued: target,
    threshold,
    ...(feed === "keywords" ? { keywords } : {}),
  };
}

export function firstSession(topics: string[]): SessionParams {
  return sessionParams(topics.length > 0 ? "keywords" : "for_you", DEFAULT_TARGET, DEFAULT_THRESHOLD, topics.slice(0, MAX_KEYWORDS));
}
