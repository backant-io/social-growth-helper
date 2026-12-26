import { beforeEach, describe, expect, it, vi } from "vitest";
import { growthApi } from "../lib/growthApi";
import type { Place } from "../lib/place";
import { clearScreen, find, press, show } from "../test/screen";
import { p3 } from "./api";
import { ScoutPage } from "./ScoutPage";

const status = (running: boolean) => ({ running, session_id: running ? "s1" : null, threshold: 72, last_params: null, recent: [] });
const open = () => show(<ScoutPage startOpen go={() => undefined} />);

beforeEach(clearScreen);

describe("the feed of watched profiles", () => {
  beforeEach(() => {
    vi.spyOn(p3, "scoutStatus").mockResolvedValue(status(false));
  });

  it("starts a session with the list of Discover", async () => {
    const start = vi.spyOn(p3, "scoutStart").mockResolvedValue("s1");
    await growthApi().watchProfile("dana_demo");
    await open();
    await press("button", "Watched");
    expect(find("dialog", "Start scouting").textContent).toContain("the 2 profiles that you watch");
    await press("button", "Start");
    expect(start.mock.calls.map(([params]) => params.feed_source)).toEqual(["watchlist"]);
  });

  it("leads to Discover when no profile is watched", async () => {
    vi.spyOn(growthApi(), "watchlist").mockResolvedValue([]);
    const visited: Place[] = [];
    await show(<ScoutPage startOpen go={(place) => visited.push(place)} />);
    await press("button", "Watched");
    expect(find("button", "Start").matches(":disabled")).toBe(true);
    await press("button", "Choose profiles");
    expect(visited).toEqual([{ section: "discover", tab: "profiles" }]);
  });
});

describe("a link that starts Scout", () => {
  it("opens the start dialog when no session runs", async () => {
    vi.spyOn(p3, "scoutStatus").mockResolvedValue(status(false));
    await open();
    find("dialog", "Start scouting");
  });

  it("shows the session that runs, because Scout refuses a second one", async () => {
    vi.spyOn(p3, "scoutStatus").mockResolvedValue(status(true));
    await open();
    expect(document.querySelector("dialog")).toBeNull();
    vi.spyOn(p3, "scoutStatus").mockResolvedValue(status(false));
    await press("button", "Stop");
    expect(document.querySelector("dialog")).toBeNull();
    await press("button", "Start scouting");
    find("dialog", "Start scouting");
  });

  it("still opens the start dialog when the state of Scout cannot be read", async () => {
    vi.spyOn(p3, "scoutStatus").mockRejectedValue(new Error("The database is locked."));
    await open();
    find("dialog", "Start scouting");
    expect(document.body.textContent).toContain("The app could not read the posts of Scout.");
    expect(document.body.textContent).not.toContain("The database is locked.");
  });
});
