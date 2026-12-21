import { p3 } from "../phase3/api";
import type { Analysis, FirstHourPost, GrowthApi, GrowthSettings, LibraryItem, ProfilesView, ReplyRow, SearchHit, WhatWorked } from "./growth";
import { addKeywords } from "../phase3/logic";
import { DEFAULT_GROWTH_SETTINGS, replyAsQueueItem } from "./growth";
import type { WatchEntry } from "./types";

const minutesAgo = (m: number) => new Date(Date.now() - m * 60_000).toISOString();
const daysAgo = (d: number, hour = 9) => {
  const t = new Date(Date.now() - d * 86_400_000);
  t.setHours(hour, 0, 0, 0);
  return t.toISOString();
};

function reply(id: string, handle: string, name: string, text: string, min: number, likes: number, extra: Partial<ReplyRow> = {}): ReplyRow {
  return {
    reply_id: `r-${id}`,
    observed_id: `o-${id}`,
    platform_post_id: id,
    handle,
    author_name: name,
    avatar_url: null,
    text,
    posted_at: minutesAgo(min),
    likes,
    media: [],
    question: text.includes("?"),
    skipped: false,
    draft_id: null,
    draft_text: null,
    draft_status: null,
    draft_error: null,
    draft_published_url: null,
    auto_draft: false,
    ...extra,
  };
}

/** In-memory stand-in for the browser preview and tests. Mirrors the backend's rules loosely. */
export function createMockGrowth(): GrowthApi {
  let settings: GrowthSettings = { ...DEFAULT_GROWTH_SETTINGS };
  const posts: FirstHourPost[] = [
    {
      post: { id: "w1", platform_post_id: "1900", handle: "you", text: "Unpopular opinion: big launch days are a vanity metric. Shipping one small improvement every Friday compounds faster.", published_at: minutesAgo(14), source: "creator", last_checked_at: minutesAgo(1), check_error: null },
      phase: "hot",
      waiting: 2,
      replies: [
        reply("2001", "sara", "Sara Kim", "Disagree, we launched big and it doubled signups. What's your data?", 2, 4, { auto_draft: true }),
        reply("2002", "marc_dev", "Marc", "This. Shipping Fridays changed how we plan.", 6, 2, { auto_draft: true }),
        reply("2003", "lena", "Lena", "Saving this.", 9, 0, { draft_status: "published", draft_text: "Thanks Lena!", draft_published_url: "https://x.com/you/status/2004" }),
      ],
    },
  ];
  const profiles: ProfilesView = {
    niches: ["local-first software", "rust", "indie hacking"],
    suggested_niches: ["shipping weekly"],
    suggestions: [
      { handle: "alicepark", name: "Alice Park", avatar_url: null, followers: 8400, niches: ["rust", "local-first software"], posts_seen: 11, posts_per_week: 11, engagement: 0.021, replied_to_you: true, worked_for_you: false, score: 0.81 },
      { handle: "marc_dev", name: "Marc Dev", avatar_url: null, followers: 3100, niches: ["indie hacking"], posts_seen: 6, posts_per_week: 6, engagement: 0.034, replied_to_you: false, worked_for_you: true, score: 0.74 },
      { handle: "junok", name: "Jun Okafor", avatar_url: null, followers: 22000, niches: ["rust"], posts_seen: 4, posts_per_week: 4, engagement: 0.012, replied_to_you: false, worked_for_you: false, score: 0.55 },
    ],
    checking: 2,
    watching: [{ id: "wl1", handle: "bob", followers: 41000, last_read_at: minutesAgo(180) }],
    watchlist_cap: 25,
    follow_enabled: false,
    followed_today: 0,
    follow_daily_cap: 10,
  };
  const analyses = new Map<string, Analysis>();
  const now = () => new Date().toISOString();
  const draftFor = (observedId: string) => {
    const r = posts.flatMap((p) => p.replies).find((x) => x.observed_id === observedId);
    if (!r) throw new Error("that reply is no longer here");
    return p3.previewDraft(replyAsQueueItem(r));
  };
  const whatWorked: WhatWorked = {
    total_posts: 9,
    mature_posts: 7,
    early: true,
    patterns: [
      { text: "Posts with media reached 2.1x your usual.", template_id: null },
      { text: "Question hooks did worse than statements.", template_id: null },
      { text: "Posts you replied to in the first hour got more replies.", template_id: null },
    ],
    worked: [
      { platform_post_id: "1800", text: "Shipping one small improvement every Friday compounds faster and tells you what users care about.", posted_at: daysAgo(3), url: "https://x.com/you/status/1800", template_id: null, template_name: "Contrarian take", template_from: "bob", has_media: true, answered_first_hour: true, impressions: 5100, likes: 120, replies: 38, reposts: 12, bookmarks: 30, mature: true, score: 2.4 },
    ],
    didnt: [
      { platform_post_id: "1700", text: "Five questions to ask before you build anything.", posted_at: daysAgo(5), url: "https://x.com/you/status/1700", template_id: null, template_name: "Question list", template_from: null, has_media: false, answered_first_hour: false, impressions: 410, likes: 3, replies: 1, reposts: 0, bookmarks: 0, mature: true, score: 0.4 },
    ],
    latest_capture: minutesAgo(30),
  };
  let followed: string[] = [];
  const library: LibraryItem[] = [];
  return {
    settings: async () => settings,
    saveSettings: async (s) => {
      settings = { ...s };
      profiles.follow_enabled = s.follow_enabled;
      profiles.follow_daily_cap = s.follow_daily_cap;
      profiles.watchlist_cap = s.watchlist_cap;
      return settings;
    },
    firstHour: async () => structuredClone(posts),
    firstHourCheck: async () => structuredClone(posts),
    watchLink: async (url) => {
      const m = url.match(/x\.com\/(\w+)\/status\/(\d+)/);
      if (!m) throw new Error("Paste a link to one of your posts on X.");
      const w = { id: `w${posts.length + 1}`, platform_post_id: m[2], handle: m[1], text: "", published_at: now(), source: "manual" as const, last_checked_at: null, check_error: null };
      posts.unshift({ post: w, phase: "hot", replies: [], waiting: 0 });
      return w;
    },
    unwatchPost: async (id) => {
      const i = posts.findIndex((p) => p.post.id === id);
      if (i >= 0) posts.splice(i, 1);
    },
    openReplyDraft: async (observedId) => draftFor(observedId),
    skipReply: async (observedId, skipped) => {
      for (const p of posts) {
        for (const r of p.replies) if (r.observed_id === observedId) r.skipped = skipped;
        p.waiting = p.replies.filter((r) => !r.skipped && r.draft_status !== "published" && r.draft_status !== "queued_for_publish" && r.draft_status !== "publishing").length;
      }
    },
    profiles: async () => ({ ...structuredClone(profiles), suggestions: profiles.suggestions.filter((s) => !followed.includes(s.handle)), followed_today: followed.length }),
    addNiche: async (topic) => {
      if (!profiles.niches.includes(topic)) profiles.niches.push(topic);
      profiles.suggested_niches = profiles.suggested_niches.filter((n) => n !== topic);
      return profiles.niches;
    },
    watchProfile: async (handle) => {
      if (profiles.watching.length >= settings.watchlist_cap) throw new Error(`You're watching ${settings.watchlist_cap} profiles. Remove one first.`);
      const w: WatchEntry = { id: `wl${Date.now()}`, handle, followers: null, added_at: now(), last_scanned_at: null };
      profiles.watching.push({ id: w.id, handle, followers: null, last_read_at: null });
      profiles.suggestions = profiles.suggestions.filter((s) => s.handle !== handle);
      return w;
    },
    unwatchProfile: async (id) => {
      profiles.watching = profiles.watching.filter((w) => w.id !== id);
    },
    dismissProfile: async (handle) => {
      profiles.suggestions = profiles.suggestions.filter((s) => s.handle !== handle);
    },
    follow: async (handle, undo) => {
      if (!undo && !settings.follow_enabled) return { ok: false, message: "Follow is off. Turn it on in Settings." };
      if (!undo && followed.length >= settings.follow_daily_cap) return { ok: false, message: "Daily follow limit reached. Back tomorrow." };
      followed = undo ? followed.filter((h) => h !== handle) : [...followed, handle];
      return { ok: true, message: null };
    },
    analysis: async (handle) => analyses.get(handle) ?? { handle, followers: null, read_at: null, posts_read: 0, replies_read: 0, early: true, patterns: [], best_posts: [], top_times: [], all_times: [], replies: null },
    readProfile: async (handle) => {
      const a: Analysis = {
        handle,
        followers: 8400,
        read_at: now(),
        posts_read: 14,
        replies_read: 20,
        early: false,
        patterns: ["Hooks that open with a number lead their best posts.", "Two of their top four posts were text-only."],
        best_posts: [{ id: "3001", text: "11 weeks of building a local-first sync engine. Here is what broke first:", posted_at: daysAgo(3, 9), likes: 1200, reposts: 40, replies: 95, bookmarks: 60, views: 90000, media: 0 }],
        top_times: [daysAgo(3, 9), daysAgo(4, 8), daysAgo(5, 9)],
        all_times: [],
        replies: { count: 20, share: 0.4, length: "short" },
      };
      analyses.set(handle, a);
      return { analysis: a, message: null };
    },
    postCandidate: async (_handle, postId) => `cand-${postId}`,
    libraryCandidate: async (item) => `cand-lib-${item.post_id}`,
    libraryList: async (query) => {
      const q = query?.trim().toLowerCase();
      if (!q) return structuredClone(library);
      return structuredClone(library.filter((i) => `${i.handle} ${i.text} ${i.source_query} ${i.niches.join(" ")}`.toLowerCase().includes(q)));
    },
    librarySave: async (item) => {
      const existing = library.find((i) => i.post_id === item.post_id);
      if (existing) return structuredClone(existing);
      const row: LibraryItem = {
        id: `lib-${item.post_id}`,
        post_id: item.post_id,
        handle: item.handle.replace(/^@/, ""),
        text: item.text,
        metrics: item.metrics,
        niches: [],
        saved_at: now(),
        source_query: item.source_query,
        author_name: item.author_name ?? "",
        avatar_url: item.avatar_url ?? null,
        posted_at: item.posted_at ?? null,
      };
      library.unshift(row);
      return structuredClone(row);
    },
    libraryUnsave: async (id) => {
      const i = library.findIndex((x) => x.id === id);
      if (i >= 0) library.splice(i, 1);
    },
    librarySearch: async (query, exclude = []) => {
      const q = query.trim();
      if (!q) throw new Error("type a keyword or @handle");
      const handle = q.startsWith("@");
      const chips = addKeywords([], exclude.join(","));
      const blocked = (h: string, text: string) =>
        chips.some((c) => {
          if (c.startsWith("@")) return h.toLowerCase() === c.slice(1).toLowerCase();
          const el = c.toLowerCase();
          return h.toLowerCase() === el || text.toLowerCase().includes(el);
        });
      const hits: SearchHit[] = [
        {
          post_id: "9001",
          handle: handle ? q.slice(1) || "alicepark" : "alicepark",
          text: "11 weeks of building a local-first sync engine. Here is what broke first:",
          metrics: { likes: 1200, reposts: 40, replies: 95, bookmarks: 60, views: 90000 },
          author_name: "Alice Park",
          avatar_url: null,
          posted_at: daysAgo(2, 9),
          signal: "90K views · 1.6% eng · 1.5K weighted",
          saved: library.some((i) => i.post_id === "9001"),
          already_engaged: false,
        },
        {
          post_id: "9002",
          handle: "marc_dev",
          text: "Unpopular: shipping Fridays beat big launch days for our indie tool.",
          metrics: { likes: 420, reposts: 18, replies: 33, bookmarks: 55, views: 22000 },
          author_name: "Marc",
          avatar_url: null,
          posted_at: daysAgo(4, 11),
          signal: "22K views · 2.5% eng · 580 weighted",
          saved: library.some((i) => i.post_id === "9002"),
          already_engaged: false,
        },
      ].filter((h) => !blocked(h.handle, h.text));
      return { query: q, kind: handle ? "handle" : "keyword", hits, message: null };
    },
    libraryPicked: async () => {
      if (library.length === 0) {
        return { picks: [], message: "Save a few strong posts first, then refresh picks.", used_ai: false };
      }
      const picks = library.slice(0, 6).map((i) => ({
        ...structuredClone(i),
        reason: i.niches.length ? `Fits ${i.niches.slice(0, 2).join(", ")}` : "Saved inspiration",
      }));
      return { picks, message: "Ranked from your niches and What worked (preview).", used_ai: false };
    },
    whatWorked: async () => whatWorked,
    ownPostCandidate: async (postId) => `cand-own-${postId}`,
  };
}
