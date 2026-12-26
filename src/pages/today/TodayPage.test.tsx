import { beforeEach, describe, expect, it, vi } from "vitest";
import { learningApi } from "../../learning/api";
import { api as appApi } from "../../lib/api";
import * as inboxApiModule from "../../lib/inboxApi";
import { growthApi } from "../../lib/growthApi";
import { createMockInbox } from "../../lib/inboxApi";
import type { Place } from "../../lib/place";
import * as todayApiModule from "../../lib/todayApi";
import { createMockToday } from "../../lib/todayApi";
import { p3 } from "../../phase3/api";
import { clearScreen, find, press, show, type } from "../../test/screen";
import { TodayPage } from "./TodayPage";

let api: ReturnType<typeof createMockToday>;
let visited: Place[];
const open = (isSetupOpen = false, onSetup = () => undefined) => show(<TodayPage go={(place) => visited.push(place)} isSetupOpen={isSetupOpen} onSetup={onSetup} />);

beforeEach(async () => {
  await clearScreen();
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

  it("says why when the day cannot be read, and tries again", async () => {
    const works = api.summary;
    api = { ...api, summary: () => Promise.reject(new Error("The database is locked.")) };
    await open();
    expect(document.body.textContent).toContain("The database is locked.");
    api.summary = works;
    await press("button", "Try again");
    find("region", "Progress");
  });

  it("offers Try again, and no start of Scout, when the posts of Scout cannot be read", async () => {
    vi.spyOn(p3, "scoutQueue").mockRejectedValueOnce(new Error("The database is locked."));
    await open();
    expect(document.body.textContent).toContain("The database is locked.");
    expect(document.body.textContent).not.toContain("Find posts to reply to");
    await press("button", "Try again");
    expect(document.body.textContent).not.toContain("The database is locked.");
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
    vi.spyOn(appApi, "browserInfo").mockResolvedValue({ ...(await appApi.browserInfo()), x_logged_in: true });
    vi.spyOn(p3, "scoutQueue").mockRejectedValueOnce(new Error("The database is locked."));
    await open();
    expect(document.body.textContent).toContain("The database is locked.");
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
