import { askBeforeRepeat } from "./askRepeat";
import { inTauri } from "./api";
import { createMockCreator } from "./creatorMock";
import type { ThreadProgress } from "./threadProgress";
import type {
  AssistKind,
  BatchSummary,
  BestTimeSuggestion,
  CreatorSettings,
  Detection,
  FormatBlueprint,
  FormatCandidate,
  FormatMatch,
  FormatRecord,
  FormatSort,
  Generated,
  ManualPost,
  OgcDraft,
  PostQueueItem,
  Processed,
  SavedComposeDraft,
  FindViralSummary,
  ScanSummary,
  ViralThresholds,
  WatchEntry,
} from "./types";

export interface CreatorApi {
  formats(sort: FormatSort, includeArchived: boolean): Promise<FormatRecord[]>;
  createFormat(blueprint: FormatBlueprint): Promise<FormatRecord>;
  updateFormat(id: string, blueprint: FormatBlueprint): Promise<FormatRecord>;
  setFormatStatus(id: string, status: "active" | "archived"): Promise<void>;
  candidates(status?: string): Promise<FormatCandidate[]>;
  dismissCandidate(id: string): Promise<void>;
  extract(candidateId: string): Promise<Processed>;
  extractPending(): Promise<BatchSummary>;
  addPost(post: ManualPost): Promise<Detection>;
  thresholds(): Promise<ViralThresholds>;
  setThresholds(t: ViralThresholds): Promise<ViralThresholds>;
  watchlist(): Promise<WatchEntry[]>;
  watchAdd(handle: string, followers: number | null): Promise<WatchEntry>;
  watchRemove(id: string): Promise<void>;
  watchScan(id: string): Promise<ScanSummary>;
  findViral(): Promise<FindViralSummary>;
  settings(): Promise<CreatorSettings>;
  saveSettings(s: CreatorSettings): Promise<CreatorSettings>;
  matchFormats(topic: string): Promise<FormatMatch[]>;
  generate(formatId: string, topic: string): Promise<Generated>;
  variation(candidateId: string): Promise<Generated>;
  /** Template-first helpers: fills editable drafts only. Does not publish. */
  assist(formatId: string, kind: AssistKind, topic: string, draftText?: string | null): Promise<Generated>;
  createBlank(formatId: string | null, text: string): Promise<OgcDraft>;
  drafts(ids: string[]): Promise<OgcDraft[]>;
  edit(id: string, text: string): Promise<OgcDraft>;
  checkMedia(paths: string[]): Promise<void>;
  setMedia(id: string, paths: string[]): Promise<OgcDraft>;
  discard(id: string): Promise<void>;
  publish(id: string, expectedText: string, expectedMedia: string[]): Promise<OgcDraft>;
  publishThread(ids: string[], expectedTexts: string[], expectedMedia: string[][]): Promise<OgcDraft[]>;
  threadProgress(): Promise<ThreadProgress[]>;
  stopThread(id: string): Promise<ThreadProgress>;
  queueList(): Promise<PostQueueItem[]>;
  queueAdd(draftId: string, scheduledFor: string | null): Promise<PostQueueItem>;
  /** Queue several drafts as one thread with the saved gap. Still needs Post confirm per part. */
  queueAddThread(draftIds: string[]): Promise<PostQueueItem[]>;
  queueReschedule(id: string, scheduledFor: string | null): Promise<PostQueueItem>;
  /** Pins a draft for later. Does not publish. */
  savesList(): Promise<SavedComposeDraft[]>;
  draftSave(draftId: string, formatId: string | null, topic: string): Promise<SavedComposeDraft>;
  draftResume(id: string): Promise<SavedComposeDraft>;
  draftSaveDelete(id: string): Promise<void>;
  /** Suggest local hours from our analytics. Never schedules or posts. */
  bestTime(tzOffsetMinutes?: number): Promise<BestTimeSuggestion>;
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    throw new Error(typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e));
  }
}

const tauriCreator: CreatorApi = {
  formats: (sort, includeArchived) => call("formats_list", { sort, includeArchived }),
  createFormat: (blueprint) => call("formats_create", { blueprint }),
  updateFormat: (id, blueprint) => call("formats_update", { id, blueprint }),
  setFormatStatus: (id, status) => call("formats_set_status", { id, status }),
  candidates: (status = "pending") => call("formats_candidates", { status }),
  dismissCandidate: (id) => call("formats_dismiss_candidate", { id }),
  extract: (candidateId) => call("formats_extract", { candidateId }),
  extractPending: () => call("formats_extract_pending"),
  addPost: (post) => call("formats_add_post", { post }),
  thresholds: () => call("formats_get_thresholds"),
  setThresholds: (thresholds) => call("formats_set_thresholds", { thresholds }),
  watchlist: () => call("formats_watchlist"),
  watchAdd: (handle, followers) => call("formats_watch_add", { handle, followers }),
  watchRemove: (id) => call("formats_watch_remove", { id }),
  watchScan: (id) => call("formats_watch_scan", { id }),
  findViral: () => call("formats_find_viral"),
  settings: () => call("creator_get_settings"),
  saveSettings: (settings) => call("creator_save_settings", { settings }),
  matchFormats: (topic) => call("creator_match_formats", { topic }),
  generate: (formatId, topic) => call("creator_generate", { formatId, topic }),
  variation: (candidateId) => call("creator_variation", { candidateId }),
  assist: (formatId, kind, topic, draftText = null) => call("creator_assist", { formatId, kind, topic, draftText }),
  createBlank: (formatId, text) => call("creator_create_blank", { formatId, text }),
  drafts: (ids) => call("creator_drafts", { ids }),
  edit: (id, text) => call("creator_edit", { id, text }),
  checkMedia: (paths) => call("creator_check_media", { paths }),
  setMedia: (id, paths) => call("creator_set_media", { id, paths }),
  discard: (id) => call("creator_discard", { id }),
  publish: (id, expectedText, expectedMedia) => askBeforeRepeat((repeatOk) => call("creator_publish", { id, expectedText, expectedMedia, repeatOk })),
  publishThread: (ids, expectedTexts, expectedMedia) => askBeforeRepeat((repeatOk) => call("creator_publish_thread", { ids, expectedTexts, expectedMedia, repeatOk })),
  threadProgress: () => call("creator_thread_progress"),
  stopThread: (id) => call("creator_stop_thread", { id }),
  queueList: () => call("creator_queue_list"),
  queueAdd: (draftId, scheduledFor) => call("creator_queue_add", { draftId, scheduledFor }),
  queueAddThread: (draftIds) => call("creator_queue_add_thread", { draftIds }),
  queueReschedule: (id, scheduledFor) => call("creator_queue_reschedule", { id, scheduledFor }),
  savesList: () => call("creator_saves_list"),
  draftSave: (draftId, formatId, topic) => call("creator_draft_save", { draftId, formatId, topic }),
  draftResume: (id) => call("creator_draft_resume", { id }),
  draftSaveDelete: (id) => call("creator_draft_save_delete", { id }),
  bestTime: (tzOffsetMinutes = new Date().getTimezoneOffset()) => call("creator_best_time", { tzOffsetMinutes }),
};

let mockInstance: CreatorApi | null = null;

/** In a plain browser the backend is an in-memory stand-in, so the page stays explorable and testable. */
export function creatorApi(): CreatorApi {
  if (inTauri()) return tauriCreator;
  mockInstance ??= createMockCreator();
  return mockInstance;
}
