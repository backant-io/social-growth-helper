import { p3 } from "../phase3/api";
import type { DraftView, MediaItem, QueueItem } from "../phase3/types";
import { inTauri } from "./api";
import { growthApi } from "./growthApi";
import { refreshNeedsAnswer } from "./needsAnswer";

export interface InboxItem {
  id: string;
  draft_id: string | null;
  handle: string;
  author_name: string | null;
  avatar_url: string | null;
  text: string;
  media: MediaItem[];
  posted_at: string | null;
  url: string;
  your_text: string | null;
  status: "waiting" | "replied" | "dismissed";
}

export interface InboxApi {
  list(): Promise<InboxItem[]>;
  check(): Promise<number>;
  dismiss(id: string): Promise<void>;
  restore(id: string): Promise<void>;
  openDraft(item: InboxItem): Promise<DraftView>;
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

const tauriInbox: InboxApi = {
  list: () => call("inbox_list"),
  check: () => call("inbox_check"),
  dismiss: (id) => call<void>("inbox_dismiss", { id }).finally(refreshNeedsAnswer),
  restore: (id) => call<void>("inbox_restore", { id }).finally(refreshNeedsAnswer),
  openDraft: (item) => growthApi().openReplyDraft(item.id),
};

export interface PlainPost {
  id: string;
  handle: string;
  name: string | null;
  avatarUrl: string | null;
  text: string;
  media: MediaItem[];
  postedAt: string | null;
  url: string;
  draftId: string | null;
  draftText: string | null;
}

export function postAsQueueItem(post: PlainPost): QueueItem {
  return {
    evaluation_id: post.id,
    session_id: null,
    post: { observed_id: post.id, platform_post_id: post.url.split("/").pop() ?? "", handle: post.handle, author_name: post.name ?? "", avatar_url: post.avatarUrl, text: post.text, has_media: post.media.length > 0, url: post.url, media: post.media },
    score: 0,
    outlier_score: null,
    breakout_flags: [],
    author_followers: null,
    author_verified: false,
    angle: "",
    reasoning: "",
    model_used: "",
    status: "pending",
    metrics: { replies: 0, reposts: 0, likes: 0, bookmarks: 0, views: 0 },
    posted_at: post.postedAt,
    draft_id: post.draftId,
    draft_text: post.draftText,
    draft_status: null,
    draft_error: null,
    draft_published_url: null,
    reposted: false,
    created_at: post.postedAt ?? "",
  };
}

export function inboxAsQueueItem(item: InboxItem, draftText: string | null = null): QueueItem {
  return postAsQueueItem({ id: item.id, handle: item.handle, name: item.author_name, avatarUrl: item.avatar_url, text: item.text, media: item.media, postedAt: item.posted_at, url: item.url, draftId: item.draft_id, draftText });
}

const PREVIEW_DRAFTS: Record<string, string> = {
  "in-1": "Fair point. Our signups came from the third small release, not from the launch day.",
  "in-2": "Rust for the core, TypeScript for the screens. The core is the part that must not break.",
};

export function createMockInbox(): InboxApi {
  const minutesAgo = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
  const person = (id: string, handle: string, author_name: string, minutes: number, text: string, your_text: string | null, status: InboxItem["status"]): InboxItem => ({
    id,
    draft_id: null,
    handle,
    author_name,
    avatar_url: null,
    text,
    media: [],
    posted_at: minutesAgo(minutes),
    url: `https://x.com/${handle}/status/${id.replace("in-", "200")}`,
    your_text,
    status,
  });
  let items: InboxItem[] = [
    person("in-1", "sara_demo", "Sara Kim", 12, "We launched big and it doubled signups. What is your data?", "Big launch days are a vanity metric. One small release each Friday compounds faster.", "waiting"),
    person("in-2", "marc_demo", "Marc Lind", 48, "@you which language do you use for local-first apps?", null, "waiting"),
    person("in-3", "lena_demo", "Lena Roth", 95, "I will keep this one.", "Big launch days are a vanity metric. One small release each Friday compounds faster.", "replied"),
  ];
  const mark = async (id: string, status: InboxItem["status"]) => {
    items = items.map((item) => (item.id === id ? { ...item, status } : item));
  };
  return {
    list: async () => items,
    check: async () => 0,
    dismiss: (id) => mark(id, "dismissed"),
    restore: (id) => mark(id, "waiting"),
    openDraft: async (item) =>
      p3.previewDraft(inboxAsQueueItem(item, PREVIEW_DRAFTS[item.id] ?? null), () => {
        items = items.map((other) => (other.id === item.id ? { ...other, status: "replied" } : other));
      }),
  };
}

let preview: InboxApi | null = null;

export function inboxApi(): InboxApi {
  if (inTauri()) return tauriInbox;
  preview ??= createMockInbox();
  return preview;
}
