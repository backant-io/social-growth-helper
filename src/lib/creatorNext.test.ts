import { describe, expect, it } from "vitest";
import { chooseNext, composeWriteIdle, quieterNext, queueIsDue, type NextInput } from "./creatorNext";
import type { FirstHourPost } from "./growth";
import type { FormatRecord, PostQueueItem } from "./types";

const format = (over: Partial<FormatRecord> = {}): FormatRecord =>
  ({
    id: "fmt-1",
    name: "Contrarian take",
    hook_formula: "h",
    skeleton: "s",
    status: "active",
    observation_count: 3,
    recent_sightings: 1,
    personal_win_rate: 0.42,
    observed_win_rate: null,
    ...over,
  }) as FormatRecord;

const hot = (): FirstHourPost =>
  ({
    post: { id: "w1", published_at: "2026-12-21T10:16:00Z" },
    phase: "hot",
    waiting: 3,
    replies: [],
  }) as unknown as FirstHourPost;

const queued = (over: Partial<PostQueueItem> = {}): PostQueueItem =>
  ({
    id: "q1",
    draft_id: "d1",
    scheduled_for: null,
    position: 1,
    created_at: "",
    thread_id: null,
    thread_index: null,
    draft: { id: "d1" },
    ...over,
  }) as PostQueueItem;

const base = (over: Partial<NextInput> = {}): NextInput => ({
  hot: null,
  queue: [],
  saveCount: 0,
  writeIdle: true,
  pendingViral: 0,
  whatWorked: null,
  formats: [format()],
  pick: null,
  pickCount: 0,
  profile: null,
  now: Date.parse("2026-12-21T10:30:00Z"),
  ...over,
});

describe("chooseNext", () => {
  it("puts first-hour replies ahead of every other stored signal", () => {
    const next = chooseNext(
      base({
        hot: hot(),
        queue: [queued()],
        saveCount: 2,
        pendingViral: 4,
        whatWorked: { total_posts: 9, mature_posts: 7, early: false, patterns: [{ text: "Media worked.", template_id: "fmt-1" }], worked: [], didnt: [], latest_capture: null },
        pick: { id: "p1" },
        pickCount: 1,
      }),
    );
    expect(next.kind).toBe("first-hour");
    expect(next.line).toBe("3 replies waiting · your post is 14 min old");
    expect(next.action).toBe("Answer replies →");
    expect(next.target).toEqual({ type: "place", place: "first-hour" });
  });

  it("then a due queued post, then idle saved drafts, then viral posts", () => {
    expect(chooseNext(base({ queue: [queued()], saveCount: 1, pendingViral: 4 })).kind).toBe("queue");
    expect(chooseNext(base({ queue: [queued({ scheduled_for: "2026-12-22T10:00:00Z" })], saveCount: 1 })).kind).toBe("saves");
    expect(chooseNext(base({ saveCount: 1, writeIdle: false, pendingViral: 4 })).kind).toBe("viral");
    expect(chooseNext(base({ saveCount: 1 })).line).toBe("1 saved draft");
  });

  it("then a What landed pattern, then a pick, then write or cold start", () => {
    const pattern = chooseNext(
      base({
        whatWorked: { total_posts: 9, mature_posts: 7, early: false, patterns: [{ text: "Screenshots did better on your last posts.", template_id: "fmt-1" }], worked: [], didnt: [], latest_capture: null },
        pick: { id: "p1" },
        pickCount: 2,
      }),
    );
    expect(pattern.kind).toBe("pattern");
    expect(pattern.line).toBe("Screenshots did better on your last posts.");
    expect(pattern.action).toBe("Write from Contrarian take");
    expect(pattern.target).toEqual({ type: "pattern", formatId: "fmt-1" });

    expect(chooseNext(base({ pick: { id: "p1" }, pickCount: 1 })).kind).toBe("pick");
    expect(chooseNext(base()).line).toBe("Pick a template and write");
    expect(chooseNext(base({ formats: [] })).line).toBe("Find viral formats or write a template");
  });
});

describe("quieterNext", () => {
  it("keeps at most two muted hints and never repeats the Next destination", () => {
    const hints = quieterNext(
      base({
        pickCount: 2,
        profile: { handle: "alicepark", name: "Alice", avatar_url: null, followers: 1, niches: ["rust"], posts_seen: 1, posts_per_week: 1, engagement: 0.1, replied_to_you: false, worked_for_you: false, score: 1 },
      }),
      chooseNext(base()),
    );
    expect(hints).toEqual([
      { text: "2 posts picked for you", place: "library" },
      { text: "@alicepark fits rust", place: "profiles" },
    ]);
    expect(quieterNext(base({ pick: { id: "p1" }, pickCount: 1, profile: { handle: "alicepark", name: "Alice", avatar_url: null, followers: 1, niches: ["rust"], posts_seen: 1, posts_per_week: 1, engagement: 0.1, replied_to_you: false, worked_for_you: false, score: 1 } }), chooseNext(base({ pick: { id: "p1" }, pickCount: 1 })))).toEqual([
      { text: "@alicepark fits rust", place: "profiles" },
    ]);
  });
});

describe("queue and write idle", () => {
  it("treats an unscheduled or due slot as ready, and a future slot as waiting", () => {
    const now = Date.parse("2026-12-21T10:30:00Z");
    expect(queueIsDue([queued()], now)).toBe(true);
    expect(queueIsDue([queued({ scheduled_for: "2026-12-21T10:00:00Z" })], now)).toBe(true);
    expect(queueIsDue([queued({ scheduled_for: "2026-12-21T12:00:00Z" })], now)).toBe(false);
  });

  it("reads Write as idle unless a batch is open", () => {
    expect(composeWriteIdle(null)).toBe(true);
    expect(composeWriteIdle(JSON.stringify({ step: "pick", batchIds: [] }))).toBe(true);
    expect(composeWriteIdle(JSON.stringify({ step: "batch", batchIds: ["d1"] }))).toBe(false);
  });
});
