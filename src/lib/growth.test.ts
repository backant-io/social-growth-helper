import { describe, expect, it } from "vitest";
import { ago, compactCount, DEFAULT_GROWTH_SETTINGS, firstHourLine, postingWindow, replyAsQueueItem, suggestionSignal, type FirstHourPost, type ReplyRow, type Suggestion } from "./growth";
import { createMockGrowth } from "./growthMock";

const NOW = Date.parse("2026-12-11T10:30:00Z");

describe("growth defaults", () => {
  it("match the locked design: Follow off, 10/day, 90 s, watch 25, background on, notifications off", () => {
    expect(DEFAULT_GROWTH_SETTINGS).toEqual({ follow_enabled: false, follow_daily_cap: 10, follow_gap_secs: 90, watchlist_cap: 25, background_lookups: true, first_hour_notifications: false });
  });
});

describe("time copy", () => {
  it("says how old things are without alarm words", () => {
    expect(ago("2026-12-11T10:30:00Z", NOW)).toBe("just now");
    expect(ago("2026-12-11T10:16:00Z", NOW)).toBe("14 min ago");
    expect(ago("2026-12-11T07:30:00Z", NOW)).toBe("3 h ago");
    expect(ago("2026-12-07T10:30:00Z", NOW)).toBe("4 d ago");
  });

  it("builds the live strip line", () => {
    const p = { post: { published_at: "2026-12-11T10:16:00Z" }, waiting: 3 } as FirstHourPost;
    expect(firstHourLine(p, NOW)).toBe("3 replies waiting · your post is 14 min old");
    expect(firstHourLine({ ...p, waiting: 1 }, NOW)).toBe("1 reply waiting · your post is 14 min old");
  });
});

describe("profile copy", () => {
  it("compacts counts", () => {
    expect([compactCount(950), compactCount(8400), compactCount(22000), compactCount(1_500_000), compactCount(null)]).toEqual(["950", "8.4K", "22K", "1.5M", ""]);
  });

  it("puts the reasons for a suggestion on one line, with no score", () => {
    const s: Suggestion = { handle: "alice", name: "Alice", avatar_url: null, followers: 8400, niches: ["rust", "local-first"], posts_seen: 11, posts_per_week: 10.6, engagement: 0.021, replied_to_you: true, worked_for_you: false, score: 0.9 };
    expect(suggestionSignal(s)).toBe("Fits rust, local-first · 11 posts/wk · 2.1% engagement · replies to you");
  });

  it("states a posting window only when the best posts cluster, in the viewer's time", () => {
    // UTC+1 viewer (offset -60, as getTimezoneOffset reports for Berlin in winter).
    const times = ["2026-12-08T08:00:00Z", "2026-12-09T08:30:00Z", "2026-12-10T09:10:00Z"];
    expect(postingWindow(times, -60)).toBe("Their best posts went out Tue to Thu, 9 am to 11 am your time.");
    expect(postingWindow(times.slice(0, 2), -60)).toBeNull();
    expect(postingWindow(["2026-12-08T08:00:00Z", "2026-12-08T08:10:00Z", "2026-12-08T08:20:00Z"], -60)).toBe("Their best posts went out on Tue, around 9 am your time.");
  });
});

describe("First hour rows", () => {
  it("become Scout-shaped queue items without touching the Scout queue", () => {
    const r: ReplyRow = { reply_id: "r", observed_id: "o1", platform_post_id: "55", handle: "sara", author_name: "Sara", avatar_url: null, text: "why?", posted_at: null, likes: 2, media: [], question: true, skipped: false, draft_id: null, draft_text: null, draft_status: null, draft_error: null, draft_published_url: null, auto_draft: true };
    const q = replyAsQueueItem(r);
    expect(q.evaluation_id).toBe("fh-o1");
    expect(q.post.url).toBe("https://x.com/sara/status/55");
    expect(q.metrics.likes).toBe(2);
  });
});

describe("growth mock", () => {
  it("keeps Follow off until it is turned on, then caps it", async () => {
    const g = createMockGrowth();
    expect(await g.follow("alicepark", false)).toEqual({ ok: false, message: "Follow is off. Turn it on in Settings." });
    await g.saveSettings({ ...DEFAULT_GROWTH_SETTINGS, follow_enabled: true, follow_daily_cap: 1 });
    expect((await g.follow("alicepark", false)).ok).toBe(true);
    expect((await g.follow("marc_dev", false)).message).toContain("Daily follow limit");
  });

  it("searches and saves library items without posting", async () => {
    const g = createMockGrowth();
    const r = await g.librarySearch("local-first");
    expect(r.kind).toBe("keyword");
    expect(r.hits.length).toBeGreaterThan(0);
    const saved = await g.librarySave({
      post_id: r.hits[0].post_id,
      handle: r.hits[0].handle,
      text: r.hits[0].text,
      metrics: r.hits[0].metrics,
      source_query: r.query,
    });
    expect((await g.libraryList()).map((i) => i.id)).toContain(saved.id);
    await g.libraryUnsave(saved.id);
    expect(await g.libraryList()).toEqual([]);
  });

  it("applies exclude chips on search and ranks picks from the saved library", async () => {
    const g = createMockGrowth();
    const all = await g.librarySearch("local-first");
    expect(all.hits.some((h) => h.handle === "marc_dev")).toBe(true);
    const filtered = await g.librarySearch("local-first", ["@marc_dev"]);
    expect(filtered.hits.every((h) => h.handle !== "marc_dev")).toBe(true);
    expect((await g.libraryPicked()).picks).toEqual([]);
    const hit = all.hits[0];
    await g.librarySave({
      post_id: hit.post_id,
      handle: hit.handle,
      text: hit.text,
      metrics: hit.metrics,
      source_query: all.query,
    });
    const picks = await g.libraryPicked();
    expect(picks.picks.length).toBe(1);
    expect(picks.picks[0].post_id).toBe(hit.post_id);
    expect(picks.used_ai).toBe(false);
  });
});
