import { vi } from "vitest";
import { p3 } from "../phase3/api";
import type { DraftView, QueueItem } from "../phase3/types";

export interface Held<T> {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (reason: Error) => void;
}

export function held<T = void>(): Held<T> {
  let resolve!: (value: T) => void;
  let reject!: (reason: Error) => void;
  const promise = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}

export function scoutPost(n: number, score = 95 - n): QueueItem {
  return {
    evaluation_id: `e${n}`,
    session_id: "s1",
    post: { observed_id: `o${n}`, platform_post_id: `${100 + n}`, handle: `person_${n}`, author_name: `Person ${n}`, avatar_url: null, text: `Post number ${n}`, has_media: false, url: `https://x.com/person_${n}/status/${100 + n}`, media: [] },
    score,
    outlier_score: null,
    breakout_flags: [],
    author_followers: null,
    author_verified: false,
    angle: "",
    reasoning: "",
    model_used: "m",
    status: "queued",
    metrics: { replies: 1, reposts: 2, likes: 3, bookmarks: 4, views: 5 },
    posted_at: null,
    draft_id: null,
    draft_text: null,
    draft_status: null,
    draft_error: null,
    draft_published_url: null,
    reposted: false,
    created_at: "",
  };
}

export function fakeScout(posts: QueueItem[]) {
  let items = posts;
  const drafts = new Map<string, DraftView>();
  const put = (draft: DraftView) => {
    drafts.set(draft.id, draft);
    return { ...draft };
  };
  const get = (id: string) => ({ ...drafts.get(id)! });
  const open = (evaluationId: string) => {
    const { post } = items.find((item) => item.evaluation_id === evaluationId)!;
    const old = [...drafts.values()].filter((draft) => draft.evaluation_id === evaluationId);
    const live = old.find((draft) => draft.status !== "discarded");
    const id = `d-${evaluationId}${"-again".repeat(old.length)}`;
    return live
      ? get(live.id)
      : put({ id, evaluation_id: evaluationId, post, angle: null, reasoning: null, score: null, outlier_score: null, breakout_flags: [], author_followers: null, kind: "reply", initial_text: "", edited_text: "", edit_distance: 0, tone_tag: null, model_used: "", actions: ["reply"], status: "draft", error_message: null, published_url: null, variants: [], steps: [], created_at: "" });
  };
  vi.spyOn(p3, "completionStatus").mockResolvedValue({ scoring: true, drafting: true, browser_navigation: true, drafting_problem: null, scoring_problem: null });
  vi.spyOn(p3, "scoutStatus").mockResolvedValue({ running: false, session_id: null, threshold: 72, last_params: null, recent: [] });
  vi.spyOn(p3, "scoutQueue").mockImplementation(async () =>
    [...items]
      .sort((a, b) => b.score - a.score)
      .map((item) => ({ ...item, draft_status: drafts.get(`d-${item.evaluation_id}`)?.status ?? null }))
      .filter((item) => item.draft_status !== "published"),
  );
  vi.spyOn(p3, "draftOpen").mockImplementation(async (id) => open(id));
  vi.spyOn(p3, "draftGet").mockImplementation(async (id) => get(id));
  const rust = {
    text: (n: number) => drafts.get(`d-e${n}`)?.edited_text,
    setStatus: (n: number, status: DraftView["status"]) => put({ ...open(`e${n}`), status }),
    add: (post: QueueItem) => {
      items = [...items, post];
    },
    save: vi.spyOn(p3, "draftSaveEdit").mockImplementation(async (id, text) => put({ ...get(id), edited_text: text })),
    setMode: vi.spyOn(p3, "draftSetMode").mockImplementation(async (id, mode) => put({ ...get(id), kind: mode })),
    generate: vi.spyOn(p3, "draftGenerate").mockImplementation(async (id, instruction) => {
      const draft = get(id);
      const text = `Idea ${draft.variants.length + 1} for @${draft.post.handle}`;
      const isKept = draft.edited_text !== "" && instruction === null;
      return put({ ...draft, variants: [...draft.variants, { id: text, text, tone: null, model_used: "m" }], ...(isKept ? {} : { initial_text: text, edited_text: text }) });
    }),
    publish: vi.spyOn(p3, "publishDraft").mockImplementation(async (id) => {
      put({ ...get(id), status: "published" });
    }),
    dismiss: vi.spyOn(p3, "scoutDismiss").mockImplementation(async (id) => {
      items = items.filter((item) => item.evaluation_id !== id);
    }),
    engage: vi.spyOn(p3, "engage").mockImplementation(async (observedId, _action, undo) => {
      items = items.map((item) => (item.post.observed_id === observedId ? { ...item, reposted: !undo } : item));
      return { ok: true, message: null, published_post_id: null };
    }),
  };
  return rust;
}
