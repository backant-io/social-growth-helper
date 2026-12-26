import { describe, expect, it } from "vitest";
import type { OwnPost } from "../../lib/growth";
import type { TodaySummary } from "../../lib/todayApi";
import { doneLine, nextActions, recentPosts, type TodayInput } from "./nextActions";

const summary = (over: Partial<TodaySummary> = {}): TodaySummary => ({ replies_today: 4, reply_goal: 10, posts_today: 0, post_goal: 1, streak_days: 2, followers: 100, followers_change_7d: 3, ...over });
const input = (over: Partial<TodayInput> = {}): TodayInput => ({ summary: summary(), isSetupOpen: false, isSignedIn: true, isXOpen: false, hasModel: true, modelProblem: null, waitingReplies: 0, isQueueDue: false, scoutPosts: 0, isScouting: false, bestPattern: null, followUpFor: null, suggestions: 0, ...over });
const ids = (over: Partial<TodayInput> = {}) => nextActions(input(over)).map(({ id }) => id);
const own = (over: Partial<OwnPost>): OwnPost => ({ platform_post_id: "1", text: "t", posted_at: null, url: "", template_id: null, template_name: null, template_from: null, has_media: null, answered_first_hour: null, impressions: null, likes: 0, replies: 0, reposts: 0, bookmarks: 0, mature: true, score: null, ...over });

describe("the next actions of the day", () => {
  it("shows only the setup while the setup is open, because nothing else can work", () => {
    expect(ids({ isSetupOpen: true, isSignedIn: false, hasModel: false, waitingReplies: 2, isQueueDue: true, followUpFor: "the post", suggestions: 3 })).toEqual(["setup"]);
  });

  it("puts the missing X login and AI first", () => {
    expect(ids({ isSignedIn: false, hasModel: false }).slice(0, 2)).toEqual(["sign-in", "model"]);
  });

  it("tells the user to sign in in the window that is open", () => {
    expect(nextActions(input({ isSignedIn: false, isXOpen: true }))[0].detail).toBe("The X window is open. Sign in there.");
  });

  it.each([
    ["open_models", "Open AI models", { kind: "go", place: { section: "settings", tab: "models" } }],
    ["try_again", "Try again", { kind: "check-model", accountId: "a" }],
  ] as const)("shows a connected AI that does not work first, with the button for %s", (fix, button, step) => {
    const [first] = nextActions(input({ modelProblem: { message: "Claude Code does not answer.", fix, account_id: "a" } }));
    expect(first).toMatchObject({ id: "model-problem", detail: "Claude Code does not answer.", button, step });
  });

  it("puts people who wait before new replies and posts", () => {
    expect(ids({ waitingReplies: 2, scoutPosts: 6 })).toEqual(["inbox", "scout", "write"]);
  });

  it("starts Scout when no post is left and the goal is open", () => {
    const [first] = nextActions(input());
    expect(first).toMatchObject({ id: "scout-start", detail: "6 replies to your goal", step: { kind: "go", place: { section: "scout", setup: true } } });
  });

  it("shows the session that already runs, because a second one cannot start", () => {
    const [first] = nextActions(input({ isScouting: true }));
    expect(first).toMatchObject({ id: "scout-running", button: "Open Scout", step: { kind: "go", place: { section: "scout", setup: false } } });
    expect(ids({ isScouting: true, scoutPosts: 2 })).toEqual(["scout", "write"]);
  });

  it("offers the queued post in place of a new one", () => {
    expect(ids({ isQueueDue: true })).toEqual(["scout-start", "queue"]);
  });

  it("is empty when the goals are reached and nobody waits", () => {
    const done = summary({ replies_today: 10, posts_today: 1 });
    expect(ids({ summary: done, scoutPosts: 6 })).toEqual([]);
    expect(doneLine(done)).toBe("You sent 10 replies and 1 post today. Come back tomorrow.");
  });

  it("never shows more than five", () => {
    expect(ids({ isSignedIn: false, hasModel: false, waitingReplies: 1, isQueueDue: true, followUpFor: "the post", suggestions: 3 })).toHaveLength(5);
  });
});

describe("the posts for a follow-up", () => {
  it("are the posts of the last three days, the best one first", () => {
    const now = Date.parse("2026-12-20T12:00:00Z");
    const posts = [own({ platform_post_id: "old", posted_at: "2026-12-10T12:00:00Z", score: 9 }), own({ platform_post_id: "good", posted_at: "2026-12-19T12:00:00Z", score: 2.4 }), own({ platform_post_id: "best", posted_at: "2026-12-18T12:00:00Z", score: 3.1 }), own({ platform_post_id: "no date", score: 5 })];
    expect(recentPosts(posts, now).map((post) => post.platform_post_id)).toEqual(["best", "good"]);
  });
});
