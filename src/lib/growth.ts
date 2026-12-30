import type { DraftView } from "../phase3/types";
import type { ScanSummary, WatchEntry } from "./types";

export interface GrowthSettings {
  follow_enabled: boolean;
  follow_daily_cap: number;
  follow_gap_secs: number;
  watchlist_cap: number;
  background_lookups: boolean;
  first_hour_notifications: boolean;
}

export const DEFAULT_GROWTH_SETTINGS: GrowthSettings = {
  follow_enabled: false,
  follow_daily_cap: 10,
  follow_gap_secs: 90,
  watchlist_cap: 25,
  background_lookups: true,
  first_hour_notifications: false,
};

export interface Suggestion {
  handle: string;
  name: string;
  avatar_url: string | null;
  followers: number | null;
  niches: string[];
  posts_seen: number;
  posts_per_week: number | null;
  engagement: number | null;
  replied_to_you: boolean;
  worked_for_you: boolean;
  score: number;
}

export interface WatchRow {
  id: string;
  handle: string;
  followers: number | null;
  last_read_at: string | null;
}

export interface ProfilesView {
  niches: string[];
  suggested_niches: string[];
  suggestions: Suggestion[];
  checking: number;
  watching: WatchRow[];
  watchlist_cap: number;
  follow_enabled: boolean;
  followed_today: number;
  follow_daily_cap: number;
}

export interface SeenPost {
  id: string;
  text: string;
  posted_at: string | null;
  likes: number;
  reposts: number;
  replies: number;
  bookmarks: number;
  views: number | null;
  media: number;
}

export interface Analysis {
  handle: string;
  followers: number | null;
  read_at: string | null;
  posts_read: number;
  replies_read: number;
  early: boolean;
  patterns: string[];
  best_posts: SeenPost[];
  top_times: string[];
  all_times: string[];
  replies: { count: number; share: number; length: string } | null;
}

export interface OwnPost {
  platform_post_id: string;
  text: string;
  posted_at: string | null;
  url: string;
  template_id: string | null;
  template_name: string | null;
  template_from: string | null;
  has_media: boolean | null;
  answered_first_hour: boolean | null;
  impressions: number | null;
  likes: number | null;
  replies: number | null;
  reposts: number | null;
  bookmarks: number | null;
  mature: boolean;
  score: number | null;
}

export interface WhatWorked {
  total_posts: number;
  mature_posts: number;
  early: boolean;
  patterns: Array<{ text: string; template_id: string | null }>;
  worked: OwnPost[];
  didnt: OwnPost[];
  latest_capture: string | null;
}

export interface FollowResult {
  ok: boolean;
  message: string | null;
}

export interface ReadResult {
  analysis: Analysis | null;
  message: string | null;
}

export interface LibraryMetrics {
  likes: number;
  reposts: number;
  replies: number;
  bookmarks: number;
  views: number | null;
}

export interface LibraryItem {
  id: string;
  post_id: string;
  handle: string;
  text: string;
  metrics: LibraryMetrics;
  niches: string[];
  saved_at: string;
  source_query: string;
  author_name: string;
  avatar_url: string | null;
  posted_at: string | null;
}

export interface SearchHit {
  post_id: string;
  handle: string;
  text: string;
  metrics: LibraryMetrics;
  author_name: string;
  avatar_url: string | null;
  posted_at: string | null;
  signal: string;
  saved: boolean;
  already_engaged: boolean;
}

export interface LibrarySearchResult {
  query: string;
  kind: string;
  hits: SearchHit[];
  message: string | null;
}

export interface LibrarySaveInput {
  post_id: string;
  handle: string;
  text: string;
  metrics: LibraryMetrics;
  source_query: string;
  author_name?: string;
  avatar_url?: string | null;
  posted_at?: string | null;
}

/** Fields for Library Rewrite → Compose (format candidate; never posts). */
export interface LibraryCandidateInput {
  post_id: string;
  handle: string;
  text: string;
  metrics: LibraryMetrics;
  author_name?: string;
  avatar_url?: string | null;
  posted_at?: string | null;
}

export interface PickedItem extends LibraryItem {
  reason: string;
}

export interface PickedResult {
  picks: PickedItem[];
  message: string | null;
  used_ai: boolean;
}

export interface GrowthApi {
  settings(): Promise<GrowthSettings>;
  saveSettings(s: GrowthSettings): Promise<GrowthSettings>;
  openReplyDraft(observedId: string): Promise<DraftView>;
  profiles(): Promise<ProfilesView>;
  addNiche(topic: string): Promise<string[]>;
  watchlist(): Promise<WatchEntry[]>;
  watchProfile(handle: string): Promise<WatchEntry>;
  watchScan(id: string): Promise<ScanSummary>;
  unwatchProfile(id: string): Promise<void>;
  dismissProfile(handle: string): Promise<void>;
  follow(handle: string, undo: boolean): Promise<FollowResult>;
  analysis(handle: string): Promise<Analysis>;
  readProfile(handle: string): Promise<ReadResult>;
  postCandidate(handle: string, postId: string): Promise<string>;
  libraryList(query?: string): Promise<LibraryItem[]>;
  librarySave(item: LibrarySaveInput): Promise<LibraryItem>;
  libraryUnsave(id: string): Promise<void>;
  librarySearch(query: string, exclude?: string[]): Promise<LibrarySearchResult>;
  libraryPicked(refresh?: boolean): Promise<PickedResult>;
  /** Force-store a format candidate for Rewrite → Compose. Never posts. */
  libraryCandidate(item: LibraryCandidateInput): Promise<string>;
  whatWorked(): Promise<WhatWorked>;
  ownPostCandidate(postId: string): Promise<string>;
}

// --- Pure helpers (tested) ---

export function minutesSince(iso: string, now: number = Date.now()): number {
  const t = Date.parse(iso);
  return Number.isNaN(t) ? 0 : Math.max(0, Math.floor((now - t) / 60_000));
}

/** "14 min ago" / "2 h ago" / "3 d ago" */
export function ago(iso: string | null, now: number = Date.now()): string {
  if (!iso) return "";
  const m = minutesSince(iso, now);
  if (m < 1) return "just now";
  if (m < 60) return `${m} min ago`;
  if (m < 48 * 60) return `${Math.floor(m / 60)} h ago`;
  return `${Math.floor(m / 1440)} d ago`;
}

export function compactCount(n: number | null | undefined): string {
  if (n == null) return "";
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(n >= 10_000_000 ? 0 : 1).replace(/\.0$/, "")}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(n >= 10_000 ? 0 : 1).replace(/\.0$/, "")}K`;
  return String(n);
}

/** "Fits rust, local-first · 11 posts/wk · 2.1% engagement · replies to you" */
export function suggestionSignal(s: Suggestion): string {
  const parts: string[] = [];
  if (s.niches.length) parts.push(`Fits ${s.niches.join(", ")}`);
  if (s.posts_per_week != null) parts.push(`${Math.round(s.posts_per_week)} posts/wk`);
  if (s.engagement != null) parts.push(`${(s.engagement * 100).toFixed(1)}% engagement`);
  if (s.replied_to_you) parts.push("replies to you");
  if (s.worked_for_you) parts.push("a template from them worked for you");
  return parts.join(" · ");
}

const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

function hourLabel(h: number): string {
  const v = ((h % 24) + 24) % 24;
  if (v === 0) return "midnight";
  if (v === 12) return "noon";
  return v < 12 ? `${v} am` : `${v - 12} pm`;
}

/**
 * Turns the timestamps of someone's best posts into a sentence in the viewer's local time.
 * Needs at least 3 timestamps; otherwise there is no honest pattern to state.
 */
export function postingWindow(times: string[], tzOffsetMinutes?: number): string | null {
  const dates = times.map((t) => new Date(t)).filter((d) => !Number.isNaN(d.getTime()));
  if (dates.length < 3) return null;
  const local = dates.map((d) => (tzOffsetMinutes === undefined ? { day: d.getDay(), hour: d.getHours() } : (() => {
    const shifted = new Date(d.getTime() - tzOffsetMinutes * 60_000);
    return { day: shifted.getUTCDay(), hour: shifted.getUTCHours() };
  })()));
  const days = [...new Set(local.map((l) => l.day))].sort((a, b) => ((a + 6) % 7) - ((b + 6) % 7));
  const hours = local.map((l) => l.hour).sort((a, b) => a - b);
  const lo = hours[Math.floor((hours.length - 1) * 0.25)];
  const hi = hours[Math.ceil((hours.length - 1) * 0.75)];
  let dayText: string;
  if (days.length >= 5) dayText = "most days";
  else if (days.length === 1) dayText = `on ${DAYS[days[0]]}`;
  else {
    const order = days.map((d) => (d + 6) % 7);
    const contiguous = order.every((d, i) => i === 0 || d === order[i - 1] + 1);
    dayText = contiguous && days.length >= 3 ? `${DAYS[days[0]]} to ${DAYS[days[days.length - 1]]}` : days.map((d) => DAYS[d]).join(", ");
  }
  const hourText = lo === hi ? `around ${hourLabel(lo)}` : `${hourLabel(lo)} to ${hourLabel(hi + 1)}`;
  return `Their best posts went out ${dayText}, ${hourText} your time.`;
}

export function scoreLabel(score: number | null): string {
  return score == null ? "" : `${score.toFixed(1)}x your usual`;
}
