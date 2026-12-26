import { beforeEach, describe, expect, it, vi } from "vitest";
import * as growthApiModule from "../../lib/growthApi";
import { createMockGrowth } from "../../lib/growthMock";
import { clearScreen, find, press, show, type } from "../../test/screen";
import { ProfilesView } from "./ProfilesView";

let api: ReturnType<typeof createMockGrowth>;
const open = () => show(<ProfilesView onStart={() => undefined} onOpenSettings={() => undefined} />);
const names = () => [...document.querySelectorAll('[aria-label="Suggested profiles"] > li')].map((row) => row.querySelector(".font-medium")?.textContent);
const watchedLine = () => [...document.querySelectorAll("summary")].map((line) => line.textContent).find((line) => line?.startsWith("Profiles you watch"));

beforeEach(async () => {
  await clearScreen();
  api = createMockGrowth();
  vi.spyOn(growthApiModule, "growthApi").mockImplementation(() => api);
});

describe("Profiles", () => {
  it("watches a followed profile and offers no second Watch, and the row stays in its place", async () => {
    await api.saveSettings({ ...(await api.settings()), follow_enabled: true });
    await open();
    const row = () => document.querySelectorAll<HTMLElement>('[aria-label="Suggested profiles"] > li')[1];
    await press("button", "Follow", row());
    expect(names()).toEqual(["Alice Park", "Marc Dev", "Jun Okafor"]);
    expect(watchedLine()).toContain("(2)");
    expect([...row().querySelectorAll("button")].map((button) => button.textContent)).toEqual(["Undo follow", "See what works"]);
    await press("button", "Undo follow", row());
    expect(names()).not.toContain("Marc Dev");
  });

  it("uses the posts that a search for viral posts read a moment ago", async () => {
    await open();
    await press("button", "Look for viral posts");
    expect(document.body.textContent).toContain("Read just now");
    const watched = [...document.querySelectorAll("details li")].at(0);
    await press("button", "See what works", watched);
    expect(document.body.textContent).toContain("read just now");
    find("button", "Read again");
  });

  it("asks for the topic, says what it is for, and has no tool as a text link", async () => {
    const view = await api.profiles();
    api = { ...api, profiles: async () => ({ ...view, niches: [], suggestions: [] }) };
    await open();
    expect(document.body.textContent).toContain("The app suggests profiles that post about it.");
    const field = document.querySelector<HTMLInputElement>("#topic");
    expect(field?.nextElementSibling?.textContent).toBe("Add");
    api = createMockGrowth();
    await clearScreen();
    await open();
    expect([find("button", "Edit"), find("button", /^Add /)].filter((button) => button.className.includes("underline"))).toEqual([]);
    await press("button", /^Add /);
    expect(document.body.textContent).toContain("shipping weekly");
  });

  it("adds a profile by its link to the list that Scout reads", async () => {
    await open();
    await type(find("textbox", "Profile to watch"), "https://x.com/dana_demo?s=20");
    await press("button", "Watch", document.querySelector("details form") ?? undefined);
    expect((await api.watchlist()).map(({ handle }) => handle)).toEqual(["bob", "dana_demo"]);
  });
});
