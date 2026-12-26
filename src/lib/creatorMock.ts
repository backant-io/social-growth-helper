import { canEdit, spacedThreadSchedules } from "./creator";
import type { CreatorApi } from "./creatorApi";
import { postLength } from "./postLength";
import type { PartState, ThreadProgress } from "./threadProgress";
import type { BestTimeSuggestion, FindViralSummary, FormatBlueprint, FormatCandidate, FormatRecord, OgcDraft, PostQueueItem, SavedComposeDraft, ViralThresholds, WatchEntry } from "./types";

let seq = 0;
const id = (p: string) => `${p}-${++seq}`;
const now = () => new Date().toISOString();

const avatar = (color: string, ch: string) =>
  "data:image/svg+xml;utf8," +
  encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" fill="${color}"/><text x="32" y="43" text-anchor="middle" fill="#fff" font-family="sans-serif" font-size="30" font-weight="700">${ch}</text></svg>`);
const chart =
  "data:image/svg+xml;utf8," +
  encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 360"><rect width="640" height="360" fill="#18181b"/><path d="M40 300 L170 250 L300 210 L440 120 L590 60" stroke="#10b981" stroke-width="5" fill="none"/><text x="40" y="54" fill="#e4e4e7" font-family="sans-serif" font-size="22" font-weight="600">Month 6: 12 to 4,100 followers</text></svg>');

const SEED_TEXT = "Unpopular opinion: hustle culture is wrong. It burns people out before they find work they love.";

function record(bp: FormatBlueprint, extra: Partial<FormatRecord> = {}): FormatRecord {
  return {
    ...bp,
    id: id("fmt"),
    observation_count: 1,
    observed_win_rate: 0.42,
    personal_win_rate: null,
    status: "active",
    origin: "detected",
    sources: [{ post_id: "1", author: "alice", url: "https://x.com/alice/status/1", seen_at: now(), score: 61 }],
    example_texts: [SEED_TEXT],
    recent_sightings: 1,
    detected_at: now(),
    updated_at: now(),
    ...extra,
  };
}

type SendResult = Pick<OgcDraft, "status"> & Partial<OgcDraft>;
type Send = (draft: OgcDraft) => SendResult | Promise<SendResult>;

const sendWithoutBrowser: Send = () => ({ status: "failed", error_message: "Browser control is only available in the desktop app, so nothing was posted." });
const isOnTheWay = ({ status }: OgcDraft) => status === "published" || status === "publishing" || status === "unconfirmed";

const seedBlueprint: FormatBlueprint = {
  name: "Contrarian take with a reason",
  archetype: "contrarian_take",
  hook_formula: "Reject a popular belief in the first line",
  structural_pattern: "Hook that rejects a belief, then one sentence on why, then a reframe",
  skeleton: "Unpopular opinion: {belief} is wrong.\n\n{reason}\n\n{reframe}",
  slots: [
    { key: "belief", label: "Popular belief", hint: "What most people in your niche accept" },
    { key: "reason", label: "Why it is wrong", hint: "One concrete consequence" },
    { key: "reframe", label: "What to do instead", hint: "" },
  ],
  media_hint: "",
};

export interface MockCreator extends CreatorApi {
  allDrafts(): OgcDraft[];
}

function stateOf({ status, published_url, error_message }: OgcDraft, isWaiting: boolean): PartState {
  if (status === "published") return { kind: "on_x", url: published_url };
  if (status === "publishing") return { kind: "goes_out" };
  if (status === "unconfirmed") return { kind: "not_confirmed" };
  if (isWaiting) return { kind: "waits" };
  return status === "failed" ? { kind: "failed", reason: error_message } : { kind: "not_sent" };
}

export function createMockCreator(send: Send = sendWithoutBrowser): MockCreator {
  let formats: FormatRecord[] = [record(seedBlueprint, { observation_count: 3, recent_sightings: 2 })];
  let candidates: FormatCandidate[] = [
    {
      id: id("cand"),
      platform_post_id: "2",
      author_handle: "bob",
      author_name: "Bob Lindqvist",
      avatar_url: avatar("#7c3aed", "B"),
      author_followers: 4200,
      text: "I spent 6 months building in public. Here is what nobody tells you: the audience is not the product.",
      media: [{ kind: "image", url: chart, poster_url: null, alt: "Follower growth chart", duration: null }],
      metrics: { likes: 1800, reposts: 210, replies: 95, bookmarks: 420, views: 190000 },
      posted_at: new Date(Date.now() - 5 * 3600_000).toISOString(),
      source: "watchlist",
      virality_score: 74,
      reasons: ["Engagement is 1.2x the author's follower count", "Bookmarks are 23% of likes"],
      status: "pending",
      format_id: null,
      error_message: null,
      created_at: now(),
    },
    {
      id: id("cand"),
      platform_post_id: "3",
      author_handle: "alice",
      author_name: "Alice Moreau",
      avatar_url: avatar("#be123c", "A"),
      author_followers: 18000,
      text: SEED_TEXT,
      media: [],
      metrics: { likes: 5200, reposts: 640, replies: 210, bookmarks: 1100, views: 610000 },
      posted_at: new Date(Date.now() - 30 * 3600_000).toISOString(),
      source: "scout",
      virality_score: 88,
      reasons: ["Reached 34x her follower count", "Saved more than most posts of this length"],
      status: "extracted",
      format_id: null,
      error_message: null,
      created_at: now(),
    },
  ];
  candidates[1].format_id = formats[0].id;
  let watch: WatchEntry[] = [];
  let drafts: OgcDraft[] = [];
  let queue: PostQueueItem[] = [];
  let saves: SavedComposeDraft[] = [];
  let sending: { ids: string[]; waitsFrom: number } | null = null;
  let thresholds: ViralThresholds = { min_engagement: 150, reach_multiple: 0.25, bookmark_ratio: 0.15, min_bookmarks: 15, assumed_followers: 5000 };
  let settings = { similarity_threshold: 0.5, max_chars: 280, thread_delay_sec: 60 };

  const draft = (text: string, status: OgcDraft["status"], formatId: string | null, batch: string | null, topic: string): OgcDraft => ({
    id: id("drf"),
    viral_format_id: formatId,
    batch_id: batch,
    topic_seed: topic,
    initial_text: text,
    edited_text: text,
    edit_distance: 0,
    media_paths: [],
    model_used: "preview",
    status,
    similarity: null,
    published_url: null,
    error_message: null,
    user_approved_at: null,
    published_at: null,
    created_at: now(),
  });
  const replaceDraft = (d: OgcDraft) => {
    drafts = drafts.map((x) => (x.id === d.id ? d : x));
    return d;
  };
  const extractOne = (cid: string) => {
    const c = candidates.find((x) => x.id === cid);
    if (!c) throw new Error("that post is no longer in your list");
    const existing = formats.find((f) => f.name === "Lesson nobody tells you" && f.status === "active");
    const f = existing
      ? { ...existing, observation_count: existing.observation_count + 1, example_texts: [...existing.example_texts, c.text].slice(0, 5), updated_at: now() }
      : record(
          {
            ...seedBlueprint,
            name: "Lesson nobody tells you",
            archetype: "story_lesson",
            hook_formula: "Open with what you did, then the lesson nobody tells you",
            skeleton: "I spent {time} {doing}. Here is what nobody tells you: {lesson}.",
            slots: [
              { key: "time", label: "How long", hint: "" },
              { key: "doing", label: "What you did", hint: "" },
              { key: "lesson", label: "The lesson", hint: "" },
            ],
          },
          { example_texts: [c.text], observed_win_rate: 0.38 },
        );
    formats = existing ? formats.map((x) => (x.id === f.id ? f : x)) : [f, ...formats];
    candidates = candidates.map((x) => (x.id === cid ? { ...x, status: "extracted", format_id: f.id } : x));
    return { candidate_id: cid, format: f, merged: Boolean(existing), similarity: existing ? 1 : null };
  };
  const find = (draftId: string) => {
    const d = drafts.find((x) => x.id === draftId);
    if (!d) throw new Error("draft not found");
    return d;
  };
  const threadOf = (draftId: string) => {
    const threadId = queue.find((q) => q.draft_id === draftId)?.thread_id;
    return threadId ? queue.filter((q) => q.thread_id === threadId).sort((a, b) => (a.thread_index ?? 0) - (b.thread_index ?? 0)) : [];
  };
  const showItem = (item: PostQueueItem): PostQueueItem => ({
    ...item,
    draft: find(item.draft_id),
    earlier_parts: threadOf(item.draft_id)
      .filter((other) => (other.thread_index ?? 0) < (item.thread_index ?? 0))
      .map((other) => find(other.draft_id))
      .filter(isOnTheWay),
  });
  const leaveQueue = (draftId: string) => {
    const thread = threadOf(draftId);
    if (thread.some((q) => canEdit(find(q.draft_id).status) || ["publishing", "unconfirmed"].includes(find(q.draft_id).status))) return;
    const gone = new Set([draftId, ...thread.map((q) => q.draft_id)]);
    queue = queue.filter((q) => !gone.has(q.draft_id));
  };
  const addThread = (draftIds: string[], delaySec: number): PostQueueItem[] => {
    if (draftIds.length < 2) throw new Error("a thread needs at least two drafts");
    const parts = draftIds.map(find);
    for (const d of parts) {
      if (!canEdit(d.status) && d.status !== "published") throw new Error(`a ${d.status} draft cannot be queued`);
      if (!d.edited_text.trim()) throw new Error("write something before adding it to the queue");
    }
    queue = queue.filter((q) => !draftIds.includes(q.draft_id));
    saves = saves.filter((s) => !draftIds.includes(s.draft_id));
    const threadId = id("thr");
    const schedules = spacedThreadSchedules(parts.length, delaySec);
    const created = parts.map((d, i) => ({ id: id("q"), draft_id: d.id, scheduled_for: schedules[i], position: queue.length + i + 1, created_at: now(), thread_id: threadId, thread_index: i, draft: d, earlier_parts: [] }));
    queue = [...queue, ...created];
    return created.map(showItem);
  };
  const progressOf = ({ ids, waitsFrom }: { ids: string[]; waitsFrom: number }): ThreadProgress => ({ parts: ids.map((did, index) => ({ draft_id: did, state: stateOf(find(did), index >= waitsFrom) })) });
  const checkClaim = (d: OgcDraft, expected: string, expectedMedia: string[]) => {
    if (d.media_paths.join() !== expectedMedia.join()) throw new Error("the media changed since you last looked at them; review the post and publish again");
    if (d.edited_text !== expected) throw new Error("the draft changed since you last looked at it; review it and publish again");
    if (!d.edited_text.trim()) throw new Error("the post is empty");
    const length = postLength(d.edited_text);
    if (length > settings.max_chars) throw new Error(`the post is ${length} characters; the limit is ${settings.max_chars}`);
    if (!canEdit(d.status)) throw new Error(`this draft is ${d.status}; it cannot be published again`);
  };
  const sendOne = async (draftId: string, expected: string, expectedMedia: string[]): Promise<OgcDraft> => {
    const d = find(draftId);
    checkClaim(d, expected, expectedMedia);
    replaceDraft({ ...d, status: "publishing" });
    const sent = replaceDraft({ ...d, error_message: null, ...(await send(d)) });
    if (sent.status === "published") {
      leaveQueue(draftId);
      saves = saves.filter((s) => s.draft_id !== draftId);
    }
    return sent;
  };

  return {
    allDrafts: () => drafts.filter((d) => d.status !== "discarded"),
    formats: async (_sort, includeArchived) => formats.filter((f) => includeArchived || f.status === "active"),
    createFormat: async (bp) => {
      const f = record(bp, { origin: "manual", observation_count: 0, observed_win_rate: null, sources: [], example_texts: [], recent_sightings: 0 });
      formats = [f, ...formats];
      return f;
    },
    updateFormat: async (fid, bp) => {
      const f = formats.find((x) => x.id === fid);
      if (!f) throw new Error("format not found");
      const next = { ...f, ...bp, updated_at: now() };
      formats = formats.map((x) => (x.id === fid ? next : x));
      return next;
    },
    setFormatStatus: async (fid, status) => {
      formats = formats.map((x) => (x.id === fid ? { ...x, status } : x));
    },
    candidates: async (status = "pending") => candidates.filter((c) => c.status === status),
    dismissCandidate: async (cid) => {
      candidates = candidates.map((c) => (c.id === cid ? { ...c, status: "dismissed" } : c));
    },
    extract: async (cid) => extractOne(cid),
    extractPending: async () => {
      const pending = candidates.filter((c) => c.status === "pending");
      let created = 0;
      let merged = 0;
      pending.forEach((c) => {
        if (extractOne(c.id).merged) merged += 1;
        else created += 1;
      });
      return { created, merged, failed: 0, stopped_reason: null };
    },
    addPost: async (post) => {
      const m = post.url.match(/(?:x|twitter)\.com\/([A-Za-z0-9_]+)\/status\/(\d+)/);
      if (!m) throw new Error("paste a post link like https://x.com/name/status/123456789");
      const known = candidates.find((c) => c.platform_post_id === m[2]);
      if (known) return { verdict: { flagged: false, score: 0, reasons: known.reasons }, candidate: null, already_known: true };
      const c: FormatCandidate = {
        id: id("cand"),
        platform_post_id: m[2],
        author_handle: m[1],
        author_name: "",
        avatar_url: null,
        media: [],
        author_followers: post.author_followers,
        text: post.text,
        metrics: { likes: post.likes, reposts: post.reposts, replies: post.replies, bookmarks: post.bookmarks, views: post.views },
        posted_at: null,
        source: "manual",
        virality_score: 0,
        reasons: ["Added by hand."],
        status: "pending",
        format_id: null,
        error_message: null,
        created_at: now(),
      };
      candidates = [c, ...candidates];
      return { verdict: { flagged: false, score: 0, reasons: c.reasons }, candidate: c, already_known: false };
    },
    thresholds: async () => thresholds,
    setThresholds: async (t) => (thresholds = t),
    watchlist: async () => watch,
    watchAdd: async (handle, followers) => {
      const h = handle.trim().replace(/^@+/, "");
      if (!/^[A-Za-z0-9_]{1,15}$/.test(h)) throw new Error(`"${handle}" is not a valid X handle (1-15 letters, digits or underscores)`);
      if (watch.some((w) => w.handle.toLowerCase() === h.toLowerCase())) throw new Error(`@${h} is already on the watchlist`);
      const w: WatchEntry = { id: id("w"), handle: h, followers, added_at: now(), last_scanned_at: null };
      watch = [...watch, w];
      return w;
    },
    watchRemove: async (wid) => {
      watch = watch.filter((w) => w.id !== wid);
    },
    watchScan: async (wid) => {
      const w = watch.find((x) => x.id === wid);
      return { handle: w?.handle ?? "", posts_read: 30, flagged: 0, new_candidates: 0 };
    },
    findViral: async (): Promise<FindViralSummary> => {
      const pending = candidates.filter((c) => c.status === "pending");
      let created = 0;
      let merged = 0;
      pending.forEach((c) => {
        if (extractOne(c.id).merged) merged += 1;
        else created += 1;
      });
      const message =
        created + merged > 0
          ? `Prepared ${created} new ${created === 1 ? "template" : "templates"}${merged ? `, ${merged} matched ${merged === 1 ? "one" : "ones"} you have` : ""}.`
          : "Checked captured posts. Nothing new went viral.";
      return { harvested: pending.length, searched: [], posts_read: pending.length, new_candidates: pending.length, created, merged, pending: 0, stopped_reason: null, message };
    },
    settings: async () => settings,
    saveSettings: async (s) => (settings = s),
    matchFormats: async () => formats.filter((f) => f.status === "active").map((f) => ({ format_id: f.id, score: 0.5 })),
    generate: async (formatId, topic) => {
      const subject = topic.trim() || "shipping small things often";
      topic = subject;
      const batch = id("batch");
      const texts = [
        `Unpopular opinion: ${topic.trim()} is overrated.\n\nMost people copy it without asking what it costs.\n\nPick the version that fits your week.`,
        `Hot take: ${topic.trim()} won't fix your real problem.\n\nThe real problem is what you skip to do it.`,
        `Everyone says ${topic.trim()} works. I tested it for a month and it mostly didn't.`,
      ];
      const created = texts.map((t) => ({ ...draft(t, "variant", formatId, batch, topic), similarity: 0.12 }));
      drafts = [...created, ...drafts];
      return { batch_id: batch, drafts: created };
    },
    assist: async (formatId, kind, topic, draftText = null) => {
      const subject = topic.trim() || "shipping small things often";
      if (kind === "rewrite" && !(draftText ?? "").trim()) throw new Error("add some draft text before asking for an edit assist");
      const batch = id("batch");
      const label = kind === "hooks" ? "Hook ideas" : kind === "thread_outline" ? "Thread outline" : "Edit assist";
      const texts =
        kind === "hooks"
          ? [`Unpopular opinion: ${subject} is overrated.`, `Hot take: ${subject} hides the real work.`, `Everyone praises ${subject}. Few measure the cost.`]
          : kind === "thread_outline"
            ? [
                `1. Open with why ${subject} fails\n2. One concrete example\n3. What to do instead\n4. Soft close`,
                `1. Hook: a belief about ${subject}\n2. The cost nobody names\n3. A smaller alternative\n4. Invite a reply`,
                `1. Contrarian line on ${subject}\n2. Proof from last week\n3. The reframe\n4. One next step`,
              ]
            : [
                `Clearer: ${(draftText ?? subject).trim().slice(0, 120)}`,
                `Tighter rewrite of the same point about ${subject}.`,
                `Same intent, stronger opening — still about ${subject}.`,
              ];
      const created = texts.map((t) => ({ ...draft(t, "variant", formatId, batch, label), similarity: 0.1 }));
      drafts = [...created, ...drafts];
      return { batch_id: batch, drafts: created };
    },
    variation: async (cid) => {
      const c = candidates.find((x) => x.id === cid);
      const f = c ? (c.format_id ?? extractOne(cid).format.id) : formats[0].id;
      const batch = id("batch");
      const label = c ? `Variation of @${c.author_handle}` : "Variation";
      const texts = [
        "I spent a year shipping weekly. Nobody tells you: consistency is the product, the audience just follows.",
        "Six months of posting daily taught me one thing: the habit is the asset, not the follower count.",
        "Here is what building in public really gave me: a reason to finish things, not an audience.",
      ];
      const created = texts.map((t) => ({ ...draft(t, "variant", f, batch, label), similarity: 0.31 }));
      drafts = [...created, ...drafts];
      return { batch_id: batch, drafts: created };
    },
    createBlank: async (formatId, text) => {
      const d = draft(text, "draft", formatId, null, "");
      drafts = [d, ...drafts];
      return d;
    },
    drafts: async (ids) => drafts.filter((d) => ids.includes(d.id) && d.status !== "discarded"),
    edit: async (did, text) => {
      const d = find(did);
      if (!canEdit(d.status)) throw new Error(`a ${d.status} draft cannot be edited`);
      return replaceDraft({ ...d, edited_text: text, status: d.status === "failed" ? "failed" : "draft", edit_distance: Math.abs(text.length - d.initial_text.length) });
    },
    checkMedia: async () => undefined,
    setMedia: async (did, paths) => replaceDraft({ ...find(did), media_paths: paths }),
    discard: async (did) => {
      const d = find(did);
      if (d.status === "published" || d.status === "publishing") throw new Error(`a ${d.status} draft cannot be discarded`);
      replaceDraft({ ...d, status: "discarded" });
      leaveQueue(did);
      saves = saves.filter((s) => s.draft_id !== did);
    },
    publish: sendOne,
    publishThread: async (ids, expected, media) => {
      ids.map(find).forEach((d, i) => d.status === "published" || checkClaim(d, expected[i], media[i]));
      if (threadOf(ids[0]).map((q) => q.draft_id).join() !== ids.join()) addThread(ids, 0);
      const thread = { ids, waitsFrom: 0 };
      sending = thread;
      for (const [i, did] of ids.entries()) {
        if (thread.waitsFrom !== i) break;
        thread.waitsFrom++;
        if (find(did).status !== "published" && (await sendOne(did, expected[i], media[i])).status !== "published") break;
      }
      sending = null;
      return ids.map(find);
    },
    threadProgress: async () => (sending ? [progressOf(sending)] : []),
    stopThread: async (did) => {
      if (!sending?.ids.includes(did)) throw new Error("This thread does not go out now.");
      sending.waitsFrom = sending.ids.length;
      return progressOf(sending);
    },
    queueList: async () =>
      queue
        .map(showItem)
        .filter((item) => canEdit(item.draft.status))
        .sort((a, b) => {
          if (!a.scheduled_for && b.scheduled_for) return -1;
          if (a.scheduled_for && !b.scheduled_for) return 1;
          return (a.scheduled_for ?? "").localeCompare(b.scheduled_for ?? "") || a.position - b.position;
        }),
    queueAdd: async (draftId, scheduledFor) => {
      const d = find(draftId);
      if (!d.edited_text.trim()) throw new Error("write something before adding it to the queue");
      if (!["variant", "draft", "failed"].includes(d.status)) throw new Error(`a ${d.status} draft cannot be queued`);
      saves = saves.filter((s) => s.draft_id !== draftId);
      const existing = queue.find((q) => q.draft_id === draftId);
      if (existing) {
        const next = { ...existing, scheduled_for: scheduledFor };
        queue = queue.map((q) => (q.id === existing.id ? next : q));
        return showItem(next);
      }
      const item: PostQueueItem = {
        id: id("q"),
        draft_id: draftId,
        scheduled_for: scheduledFor,
        position: queue.length + 1,
        created_at: now(),
        thread_id: null,
        thread_index: null,
        draft: d,
        earlier_parts: [],
      };
      queue = [...queue, item];
      return item;
    },
    queueAddThread: async (draftIds) => addThread(draftIds, settings.thread_delay_sec),
    queueReschedule: async (qid, scheduledFor) => {
      const cur = queue.find((q) => q.id === qid);
      if (!cur) throw new Error("queue item not found");
      const next = { ...cur, scheduled_for: scheduledFor };
      queue = queue.map((q) => (q.id === qid ? next : q));
      return showItem(next);
    },
    savesList: async () =>
      [...saves]
        .map((s) => ({ ...s, draft: find(s.draft_id) }))
        .filter((s) => ["variant", "draft", "failed"].includes(s.draft.status))
        .sort((a, b) => b.updated_at.localeCompare(a.updated_at)),
    draftSave: async (draftId, formatId, topic) => {
      const d = find(draftId);
      if (!d.edited_text.trim() && !d.media_paths.length) throw new Error("write something before saving");
      if (!["variant", "draft", "failed"].includes(d.status)) throw new Error(`a ${d.status} draft cannot be saved`);
      queue = queue.filter((q) => q.draft_id !== draftId);
      const existing = saves.find((s) => s.draft_id === draftId);
      const stamp = now();
      if (existing) {
        const next: SavedComposeDraft = {
          ...existing,
          format_id: formatId ?? d.viral_format_id,
          topic,
          updated_at: stamp,
          draft: d,
        };
        saves = saves.map((s) => (s.id === existing.id ? next : s));
        return next;
      }
      const item: SavedComposeDraft = {
        id: id("sv"),
        draft_id: draftId,
        format_id: formatId ?? d.viral_format_id,
        topic,
        updated_at: stamp,
        created_at: stamp,
        draft: d,
      };
      saves = [item, ...saves];
      return item;
    },
    draftResume: async (sid) => {
      const cur = saves.find((s) => s.id === sid);
      if (!cur) throw new Error("saved draft not found");
      const next: SavedComposeDraft = { ...cur, updated_at: now(), draft: find(cur.draft_id) };
      saves = saves.map((s) => (s.id === sid ? next : s));
      return next;
    },
    draftSaveDelete: async (sid) => {
      saves = saves.filter((s) => s.id !== sid);
    },
    bestTime: async (): Promise<BestTimeSuggestion> => ({
      status: "ready",
      hours: [
        { hour: 10, weight: 20 },
        { hour: 18, weight: 12 },
      ],
      sample_count: 40,
      span_days: 16,
      message: "People answer you most around 10 am and 6 pm.",
    }),
  };
}
