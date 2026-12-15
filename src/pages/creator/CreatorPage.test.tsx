import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { ASSIST_LABELS } from "../../lib/contentAssist";
import type { FirstHourPost } from "../../lib/growth";
import type { BestTimeSuggestion, OgcDraft, PostQueueItem, SavedComposeDraft } from "../../lib/types";
import { BestTimeBody } from "./BestTimePanel";
import { templateStat, untouched } from "./ComposeView";
import { CreatorPage, GROWTH_VIEWS, liveStripPost, storedGrowthView } from "./CreatorPage";
import { DraftRow, outcomeLine } from "./DraftRow";
import { QueuePanel } from "./QueuePanel";
import { SavedDraftsPanel } from "./SavedDraftsPanel";
import { viralSignal } from "./ViralPostsView";

const draft = (over: Partial<OgcDraft> = {}): OgcDraft => ({
  id: "d1",
  viral_format_id: null,
  batch_id: "b",
  topic_seed: "",
  initial_text: "hello",
  edited_text: "hello",
  edit_distance: 0,
  media_paths: [],
  model_used: "m",
  status: "variant",
  similarity: null,
  published_url: null,
  error_message: null,
  user_approved_at: null,
  published_at: null,
  created_at: "",
  ...over,
});

describe("Creator shell", () => {
  it("has two tabs and the agreed Growth hacking order with Research in the middle", () => {
    const html = renderToStaticMarkup(<CreatorPage locked={false} />);
    expect(html).toContain(">Compose<");
    expect(html).toContain(">Growth hacking<");
    expect(GROWTH_VIEWS.map((v) => v.label)).toEqual(["First hour", "Viral posts", "Library", "Research", "Profiles", "DMs"]);
    expect(GROWTH_VIEWS.map((v) => v.id)).not.toContain("what-worked");
  });

  it("opens Research when a prior build had stored the removed What worked tab", () => {
    const store = new Map<string, string>([["creator.growthView", "what-worked"]]);
    const stub = {
      getItem: (k: string) => store.get(k) ?? null,
      setItem: (k: string, v: string) => {
        store.set(k, v);
      },
      removeItem: (k: string) => {
        store.delete(k);
      },
      clear: () => store.clear(),
      key: (_i: number) => null as string | null,
      length: 0,
    } satisfies Storage;
    const prev = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
    Object.defineProperty(globalThis, "localStorage", { configurable: true, value: stub });
    expect(storedGrowthView()).toBe("research");
    if (prev) Object.defineProperty(globalThis, "localStorage", prev);
    else Reflect.deleteProperty(globalThis, "localStorage");
  });

  it("shows the live strip only for a hot post with replies waiting", () => {
    const p = (phase: FirstHourPost["phase"], waiting: number) => ({ post: { id: `${phase}${waiting}` }, phase, waiting, replies: [] }) as unknown as FirstHourPost;
    expect(liveStripPost([p("cooling", 4), p("hot", 0)])).toBeNull();
    expect(liveStripPost([p("hot", 1), p("hot", 3)])?.waiting).toBe(3);
  });
});

describe("Compose", () => {
  it("clears only untouched variants on a new batch", () => {
    expect(untouched(draft())).toBe(true);
    expect(untouched(draft({ edit_distance: 4 }))).toBe(false);
    expect(untouched(draft({ status: "draft" }))).toBe(false);
  });

  it("labels template results honestly", () => {
    expect(templateStat({ personal_win_rate: 0.42, observed_win_rate: 0.9, observation_count: 3 })).toBe("42% worked · 3x");
    expect(templateStat({ personal_win_rate: null, observed_win_rate: 0.38, observation_count: 2 })).toBe("38% from viral posts · 2x");
    expect(templateStat({ personal_win_rate: null, observed_win_rate: null, observation_count: 1 })).toBe("New · 1x");
  });
});

describe("Draft row", () => {
  it("uses calm publish outcomes with at most one action", () => {
    expect(outcomeLine(draft({ status: "unconfirmed" }))).toEqual({ text: "Not confirmed yet" });
    expect(outcomeLine(draft({ status: "failed", error_message: "The compose box did not appear." }))).toEqual({ text: "Didn't post", action: "retry", reason: "The compose box did not appear." });
    expect(outcomeLine(draft({ status: "publishing" }))).toEqual({ text: "Checking…" });
    expect(outcomeLine(draft())).toBeNull();
  });

  const row = (over: Partial<OgcDraft>) => renderToStaticMarkup(<DraftRow draft={draft(over)} threshold={0.5} maxChars={280} locked={false} onChanged={() => undefined} onRemoved={() => undefined} />);

  it("asks the owner to decide an unknown result, and shows no Post button until then", () => {
    const html = row({ status: "unconfirmed", unknown_result: { draft_id: "d1", what: "your own post of 2026-12-14 21:05 UTC", look_url: "https://x.com/me", text_known: true, can_deny: true } });
    for (const part of ["Not confirmed yet. Is it on X?", 'href="https://x.com/me"', ">Look on X<", ">It is on X<", ">It is not on X, post again<"]) expect(html).toContain(part);
    expect(html).not.toContain(">Post<");
  });

  it("offers no way to post an old text again, because it can differ from the text on X", () => {
    const html = row({ status: "unconfirmed", unknown_result: { draft_id: "d1", what: "your own post", look_url: "https://x.com/me", text_known: false, can_deny: false } });
    for (const part of ["The text can be different from the text on X.", ">Look on X<", ">It is on X<", ">Discard<"]) expect(html).toContain(part);
    expect(html).not.toContain("post again");
  });

  it("names the other draft with the same text and shows why a post did not go out", () => {
    const blocked = row({ status: "draft", unknown_result: { draft_id: "d2", what: "your reply to @naval of 2026-12-14 21:05 UTC", look_url: "https://x.com/naval/status/1", text_known: true, can_deny: true } });
    expect(blocked).toContain("The same text in your reply to @naval of 2026-12-14 21:05 UTC is not confirmed yet.");
    expect(blocked).toContain(">It is not on X<");
    expect(row({ status: "failed", error_message: "The compose box did not appear." })).toContain("Didn&#x27;t post: The compose box did not appear.");
  });

  it("no longer needs the visible X window to post", () => {
    const html = renderToStaticMarkup(<DraftRow draft={draft()} threshold={0.5} maxChars={280} locked={false} onChanged={() => undefined} onRemoved={() => undefined} />);
    expect(html).not.toContain("Open the X window");
    expect(html).toContain(">Post<");
    expect(html).toContain("+ Media");
    expect(html).toContain(">Emoji<");
    expect(html).toContain(">Path<");
    expect(html).toContain(">Queue<");
  });

  it("shows the Emoji control beside Media without opening Post confirm", () => {
    const html = renderToStaticMarkup(
      <DraftRow draft={draft()} threshold={0.5} maxChars={280} locked={false} onChanged={() => undefined} onRemoved={() => undefined} />,
    );
    expect(html).toContain(">Emoji<");
    expect(html).toContain("Insert emoji at the cursor");
    expect(html).toContain('aria-expanded="false"');
    expect(html).not.toContain("Post this to X?");
  });

  it("labels GIF attachments and keeps Post confirm as the gate", () => {
    const html = renderToStaticMarkup(
      <DraftRow
        draft={draft({ media_paths: ["/tmp/loop.gif"] })}
        threshold={0.5}
        maxChars={280}
        locked={false}
        onChanged={() => undefined}
        onRemoved={() => undefined}
      />,
    );
    expect(html).toContain("GIF · loop.gif");
    expect(html).toContain("Attach images, a GIF or video");
    expect(html).not.toContain("Post this to X?");
  });

  it("offers Edit assist beside Post, and Post still opens confirm rather than sending", () => {
    const html = renderToStaticMarkup(
      <DraftRow draft={draft()} threshold={0.5} maxChars={280} locked={false} onChanged={() => undefined} onRemoved={() => undefined} onRewrite={() => undefined} />,
    );
    expect(html).toContain(ASSIST_LABELS.rewrite);
    expect(html).toContain(">Post<");
    expect(html).toContain("Rewrite into three editable drafts. Still needs Post confirm.");
    // Confirm modal only appears after the user clicks Post.
    expect(html).not.toContain("Post this to X?");
  });

  it("flags engagement asks and hashtag stuffing without removing Post", () => {
    const bait = renderToStaticMarkup(
      <DraftRow
        draft={draft({ edited_text: "Big news — Reply YES and I'll send the deck." })}
        threshold={0.5}
        maxChars={280}
        locked={false}
        onChanged={() => undefined}
        onRemoved={() => undefined}
      />,
    );
    expect(bait).toContain("Looks like an engagement ask. X often devalues these.");
    expect(bait).toContain(">Post<");

    const tags = renderToStaticMarkup(
      <DraftRow
        draft={draft({ edited_text: "Shipped #rust #tauri #desktop today" })}
        threshold={0.5}
        maxChars={280}
        locked={false}
        onChanged={() => undefined}
        onRemoved={() => undefined}
      />,
    );
    expect(tags).toContain("Three or more hashtags — that can look like stuffing.");
    expect(tags).toContain(">Post<");

    const clean = renderToStaticMarkup(
      <DraftRow draft={draft({ edited_text: "We shipped the pricing page this week." })} threshold={0.5} maxChars={280} locked={false} onChanged={() => undefined} onRemoved={() => undefined} />,
    );
    expect(clean).not.toContain("engagement ask");
    expect(clean).not.toContain("hashtags");
  });

  it("offers Watch replies once posted", () => {
    const html = renderToStaticMarkup(<DraftRow draft={draft({ status: "published", published_url: "https://x.com/me/status/1" })} threshold={0.5} maxChars={280} locked={false} onChanged={() => undefined} onRemoved={() => undefined} onWatchReplies={() => undefined} />);
    expect(html).toContain("Posted");
    expect(html).toContain("Watch replies →");
  });
});

describe("Content AI helpers", () => {
  it("exposes Hook ideas and Thread outline labels for Compose", () => {
    expect(ASSIST_LABELS.hooks).toBe("Hook ideas");
    expect(ASSIST_LABELS.thread_outline).toBe("Thread outline");
  });
});

describe("Post queue ownership gate", () => {
  const item = (over: Partial<PostQueueItem> = {}): PostQueueItem => ({
    id: "q1",
    draft_id: "d1",
    scheduled_for: null,
    position: 1,
    created_at: "",
    thread_id: null,
    thread_index: null,
    draft: draft({ edited_text: "queued text" }),
    ...over,
  });

  it("shows queued items with Post that still requires confirm — never auto-send copy", () => {
    const html = renderToStaticMarkup(
      <QueuePanel
        items={[
          item({ draft: draft({ edited_text: "queued text", media_paths: ["/tmp/loop.gif"] }) }),
          item({ id: "q2", draft_id: "d2", scheduled_for: "2099-01-01T12:00:00Z", draft: draft({ id: "d2", edited_text: "later" }) }),
        ]}
        locked={false}
        onChanged={() => undefined}
        onDraftChanged={() => undefined}
      />,
    );
    expect(html).toContain("Queue · 2");
    expect(html).toContain("queued text");
    expect(html).toContain("With 1 GIF");
    expect(html).toContain("Nothing posts until you confirm.");
    expect(html).not.toContain("Autopilot");
    expect(html).not.toContain("auto-post");
    expect(html).toContain(">Post<");
    expect(html).toContain(">Remove<");
    expect(html).toContain(">Reschedule<");
    // Confirm modal is closed until Post is clicked — ownership gate stays in the UI.
    expect(html).not.toContain("Post this to X?");
  });

  it("hides when the queue is empty", () => {
    const html = renderToStaticMarkup(<QueuePanel items={[]} locked={false} onChanged={() => undefined} onDraftChanged={() => undefined} />);
    expect(html).toBe("");
  });
});

describe("Saved drafts ownership gate", () => {
  const saved = (over: Partial<SavedComposeDraft> = {}): SavedComposeDraft => ({
    id: "sv1",
    draft_id: "d1",
    format_id: "fmt",
    topic: "shipping",
    updated_at: "",
    created_at: "",
    draft: draft({ edited_text: "parked for later", status: "draft" }),
    ...over,
  });

  it("lists Resume and Delete with no auto-post language", () => {
    const html = renderToStaticMarkup(
      <SavedDraftsPanel items={[saved()]} onChanged={() => undefined} onResume={() => undefined} />,
    );
    expect(html).toContain("Saved drafts (1)");
    expect(html).toContain("parked for later");
    expect(html).toContain(">Resume<");
    expect(html).toContain(">Delete<");
    expect(html).toContain("Nothing posts until you confirm.");
    expect(html).not.toContain("Autopilot");
    expect(html).not.toContain("auto-post");
  });

  it("hides when there are no saves", () => {
    const html = renderToStaticMarkup(<SavedDraftsPanel items={[]} onChanged={() => undefined} onResume={() => undefined} />);
    expect(html).toBe("");
  });

  it("shows Save on an editable draft row", () => {
    const html = renderToStaticMarkup(
      <DraftRow
        draft={draft({ status: "draft", edited_text: "keep this" })}
        threshold={0.5}
        maxChars={280}
        locked={false}
        onChanged={() => undefined}
        onRemoved={() => undefined}
      />,
    );
    expect(html).toContain(">Save<");
    expect(html).toContain(">Queue<");
    expect(html).toContain(">Post<");
  });
});

describe("Best time suggest-only", () => {
  const insufficient: BestTimeSuggestion = {
    status: "insufficient",
    hours: [],
    sample_count: 2,
    span_days: 3,
    message: "Need about 2 weeks of replies or profile visits before we can suggest hours.",
  };
  const ready: BestTimeSuggestion = {
    status: "ready",
    hours: [
      { hour: 10, weight: 20 },
      { hour: 18, weight: 12 },
    ],
    sample_count: 40,
    span_days: 16,
    message: "Your audience tends to engage around 10 am and 6 pm. Suggestion only — nothing auto-schedules.",
  };

  it("shows a calm empty state without inventing generic peak hours", () => {
    const html = renderToStaticMarkup(<BestTimeBody suggestion={insufficient} />);
    expect(html).toContain("2 weeks");
    expect(html).not.toContain("9 am");
    expect(html).not.toContain("Autopilot");
    expect(html).not.toContain("auto-post");
  });

  it("surfaces suggested hours with suggest-only copy", () => {
    const html = renderToStaticMarkup(<BestTimeBody suggestion={ready} />);
    expect(html).toContain("Around 10 am and 6 pm");
    expect(html).toContain("Suggestion only");
    expect(html).toContain("nothing auto-schedules");
    expect(html).not.toContain("Autopilot");
    expect(html).not.toContain("auto-post");
  });
});

describe("Viral posts", () => {
  it("puts why a post went viral on one signal line", () => {
    expect(viralSignal({ metrics: { likes: 100, reposts: 0, replies: 0, bookmarks: 23, views: 45_000 }, author_followers: 1000, virality_score: 74 })).toBe("Virality 74 · 45x reach · 0.3% engagement · 23% saves");
  });
});
