import { beforeEach, describe, expect, it, vi } from "vitest";
import * as inboxApiModule from "../../lib/inboxApi";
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

  it("offers one reply under a strong post, and sends it only after a click", async () => {
    vi.spyOn(inboxApiModule, "inboxApi").mockImplementation(() => ({ ...createMockInbox(), list: async () => [] }));
    const summary = await api.summary();
    api = { ...api, summary: async () => ({ ...summary, replies_today: 10, posts_today: 1 }) };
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
});
