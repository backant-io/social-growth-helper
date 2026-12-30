import { act } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { learningApi } from "../../learning/api";
import { api as realApi } from "../../lib/api";
import * as creatorApiModule from "../../lib/creatorApi";
import { createMockCreator } from "../../lib/creatorMock";
import * as inboxApiModule from "../../lib/inboxApi";
import { growthApi } from "../../lib/growthApi";
import { createMockInbox } from "../../lib/inboxApi";
import type { Place } from "../../lib/place";
import * as todayApiModule from "../../lib/todayApi";
import { createMockToday } from "../../lib/todayApi";
import type { ProviderAccountView } from "../../lib/types";
import { p3 } from "../../phase3/api";
import type { ModelProblem } from "../../phase3/types";
import { clearScreen, find, press, settle, show, type } from "../../test/screen";
import { TodayPage } from "./TodayPage";

const ACCOUNT: ProviderAccountView = { id: "a", provider_type: "claude_cli", label: "", billing_lane: "subscription", status: "connected", last_verified_at: null, last_error: null, has_secret: false, config: { custom_models: [], endpoint_override: null, cli_binary_path: null }, models: [], personal_use_notice: null };

let api: ReturnType<typeof createMockToday>;
let visited: Place[];
const open = (isSetupOpen = false, onSetup = () => undefined) => show(<TodayPage go={(place) => visited.push(place)} isSetupOpen={isSetupOpen} onSetup={onSetup} />);

beforeEach(async () => {
  await clearScreen();
  vi.restoreAllMocks();
  visited = [];
  api = createMockToday();
  vi.spyOn(todayApiModule, "todayApi").mockImplementation(() => api);
  vi.spyOn(inboxApiModule, "inboxApi").mockImplementation(createMockInbox);
});

describe("Today", () => {
  it("shows the progress and a short list with one button for each action", async () => {
    await open();
    const progress = find("region", "Progress").textContent;
    for (const part of ["Replies4 of 10", "Posts0 of 1", "Followers1,284", "+26 in 7 days", "3 days in a row"]) expect(progress).toContain(part);
    const rows = [...document.querySelectorAll("ol > li")];
    expect(rows.length).toBeGreaterThan(1);
    expect(rows.length).toBeLessThanOrEqual(5);
    for (const row of rows) expect(row.querySelectorAll("button")).toHaveLength(1);
    await press("button", "Answer");
    expect(visited).toEqual([{ section: "inbox", tab: "replies" }]);
  });

  it("says what to do in the X window after it is open, and shows no error", async () => {
    const closed = await realApi.browserInfo();
    const read = vi.spyOn(realApi, "browserInfo").mockResolvedValue(closed);
    vi.spyOn(realApi, "launchX").mockImplementation(async () => void read.mockResolvedValue({ ...closed, running: true }));
    await open();
    await press("button", "Open the X window");
    expect(document.body.textContent).toContain("The X window is open. Sign in there.");
    expect(document.querySelector("[role=alert]")).toBeNull();
  });

  it("checks a connected AI that does not work, and the problem goes away", async () => {
    const problem: ModelProblem = { message: "Claude Code does not answer.", fix: "try_again", account_id: "a" };
    const status = { scoring: true, drafting: true, browser_navigation: true, drafting_problem: problem, scoring_problem: null };
    const read = vi.spyOn(p3, "completionStatus").mockResolvedValue(status);
    const check = vi.spyOn(realApi, "llmHealthCheckProvider").mockImplementation(async () => {
      read.mockResolvedValue({ ...status, drafting_problem: null });
      throw new Error("The check did not end.");
    });
    await open();
    expect(document.querySelector("ol > li + li")?.textContent).toContain("Claude Code does not answer.");
    await press("button", "Try again");
    expect(document.body.textContent).toContain("The check did not end.");
    check.mockResolvedValue(ACCOUNT);
    await press("button", "Try again");
    expect(check).toHaveBeenCalledWith("a");
    expect(document.body.textContent).not.toContain("Claude Code does not answer.");
  });

  it("shows that it checks the AI, and why the AI still does not work", async () => {
    const drafting_problem: ModelProblem = { message: "Claude Code does not answer.", fix: "try_again", account_id: "a" };
    vi.spyOn(p3, "completionStatus").mockResolvedValue({ scoring: true, drafting: true, browser_navigation: true, drafting_problem, scoring_problem: null });
    let answer = (_: ProviderAccountView) => undefined as void;
    vi.spyOn(realApi, "llmHealthCheckProvider").mockImplementation(() => new Promise((resolve) => (answer = resolve)));
    await open();
    await press("button", "Try again");
    expect(find("button", "One moment…").matches(":disabled")).toBe(true);
    await act(async () => answer({ ...ACCOUNT, status: "needs_login", last_error: "Run `claude login` in your terminal." }));
    await settle();
    expect(document.querySelector("[role=alert]")?.textContent).toBe("Run `claude login` in your terminal.");
    find("button", "Try again");
  });

  it("says that a post of the queue is ready when its time comes, while the page stays open", async () => {
    const creator = createMockCreator();
    vi.spyOn(creatorApiModule, "creatorApi").mockImplementation(() => creator);
    const nine = new Date(2027, 1, 3, 9).getTime();
    vi.useFakeTimers({ now: nine - 60_000 });
    try {
      const draft = await creator.createBlank(null, "for nine");
      await creator.queueAdd(draft.id, new Date(nine).toISOString());
      await open();
      expect(document.body.textContent).toContain("Write a post");
      await act(async () => vi.advanceTimersByTime(90_000));
      await settle();
      expect(document.body.textContent).toContain("A post from your queue is ready");
    } finally {
      vi.useRealTimers();
    }
  });

  it("saves new goals", async () => {
    await open();
    await press("button", "Change goals");
    const dialog = find("dialog", "Your goals for one day");
    await type(find("textbox", "Replies", dialog), "20");
    await press("button", "Save", dialog);
    expect(find("region", "Progress").textContent).toContain("4 of 20");
  });

  it("leads to the setup first when it is not finished", async () => {
    const onSetup = vi.fn();
    await open(true, onSetup);
    await press("button", "Finish setup");
    expect(onSetup).toHaveBeenCalledTimes(1);
  });

  it("says so when the day cannot be read, and tries again", async () => {
    const works = api.summary;
    api = { ...api, summary: () => Promise.reject(new Error("The database is locked.")) };
    await open();
    expect(document.body.textContent).toContain("The app could not read your day.");
    expect(document.body.textContent).not.toContain("The database is locked.");
    api.summary = works;
    await press("button", "Try again");
    find("region", "Progress");
  });

  it("offers Try again, and no start of Scout, when the posts of Scout cannot be read", async () => {
    vi.spyOn(p3, "scoutQueue").mockRejectedValueOnce(new Error("The database is locked."));
    await open();
    expect(document.body.textContent).toContain("The app could not read all parts of your day.");
    expect(document.body.textContent).not.toContain("The database is locked.");
    expect(document.body.textContent).not.toContain("Find posts to reply to");
    await press("button", "Try again");
    expect(document.body.textContent).not.toContain("The app could not read");
    expect(find("region", /^Next/).textContent).toMatch(/Reply to \d+ posts? from Scout/);
  });

  async function reachGoals() {
    vi.spyOn(inboxApiModule, "inboxApi").mockImplementation(() => ({ ...createMockInbox(), list: async () => [] }));
    const summary = await api.summary();
    api = { ...api, summary: async () => ({ ...summary, replies_today: 10, posts_today: 1 }) };
  }

  it("does not say that the day is done when a list cannot be read", async () => {
    await reachGoals();
    api = { ...api, followUp: async () => null, summary: async () => ({ ...(await createMockToday().summary()), replies_today: 2, posts_today: 1 }) };
    vi.spyOn(learningApi, "proposedCount").mockResolvedValue(0);
    vi.spyOn(p3, "completionStatus").mockResolvedValue({ scoring: true, drafting: true, browser_navigation: true, drafting_problem: null, scoring_problem: null });
    vi.spyOn(realApi, "browserInfo").mockResolvedValue({ ...(await realApi.browserInfo()), x_logged_in: true });
    vi.spyOn(p3, "scoutQueue").mockRejectedValueOnce(new Error("The database is locked."));
    await open();
    expect(document.body.textContent).toContain("The app could not read all parts of your day.");
    expect([...document.querySelectorAll("ol > li")].map((row) => row.textContent)).toEqual([]);
    expect(document.body.textContent).not.toContain("Done for today");
    await press("button", "Try again");
    expect(find("region", /^Next/).textContent).toMatch(/Reply to \d+ posts? from Scout/);
  });

  it("does not offer the reply again after the user skipped it", async () => {
    await reachGoals();
    await open();
    await press("button", "Add a reply");
    await press("button", "Skip this post", find("dialog", "Reply under your post"));
    expect(document.querySelector("dialog")).toBeNull();
    expect(document.body.textContent).not.toContain("Add a reply under your strong post");
  });

  it("keeps the dialog and says why when the skip fails", async () => {
    await reachGoals();
    api = { ...api, skipFollowUp: () => Promise.reject(new Error("The database is locked.")) };
    await open();
    await press("button", "Add a reply");
    await press("button", "Skip this post", find("dialog", "Reply under your post"));
    expect(find("dialog", "Reply under your post").textContent).toContain("The database is locked.");
  });

  it("offers one reply under a strong post, and sends it only after a click", async () => {
    await reachGoals();
    const send = vi.spyOn(p3, "publishDraft");
    await open();
    await press("button", "Add a reply");
    const dialog = find("dialog", "Reply under your post");
    expect((find("textbox", "Your reply", dialog) as HTMLTextAreaElement).value).toContain("I wrote the full list down.");
    expect(send).not.toHaveBeenCalled();
    await press("button", "Reply", dialog);
    expect(send).toHaveBeenCalledTimes(1);
    expect(dialog.textContent).toContain("Posted");
    api.followUp = async () => null;
    await press("button", "Close", dialog);
    expect(document.body.textContent).not.toContain("Add a reply under your strong post");
  });

  it("asks for the strong post itself and not for the best posts of all time", async () => {
    await reachGoals();
    vi.spyOn(growthApi(), "whatWorked").mockResolvedValue({ total_posts: 0, mature_posts: 0, early: true, patterns: [], worked: [], didnt: [], latest_capture: null });
    api = { ...api, followUp: async () => ({ post_id: "7001", post_text: "A post of this morning that spreads now", draft_id: "follow-7001", text: "" }) };
    await open();
    expect(document.body.textContent).toContain("A post of this morning that spreads now");
    find("button", "Add a reply");
  });

  it("does not count a reply that goes out now as a post that waits", async () => {
    const [post] = await p3.scoutQueue();
    const queue = [null, "draft", "queued_for_publish", "publishing"].map((draft_status, i) => ({ ...post, evaluation_id: `q${i}`, draft_status }));
    vi.spyOn(p3, "scoutQueue").mockResolvedValue(queue);
    await open();
    expect(document.body.textContent).toContain("Reply to 2 posts from Scout");
  });

  it("opens the session that runs in place of a second one", async () => {
    vi.spyOn(p3, "scoutQueue").mockResolvedValue([]);
    vi.spyOn(p3, "scoutStatus").mockResolvedValue({ running: true, session_id: "s1", threshold: 72, last_params: null, recent: [] });
    await open();
    await press("button", "Open Scout");
    expect(visited).toEqual([{ section: "scout", setup: false }]);
  });
});
