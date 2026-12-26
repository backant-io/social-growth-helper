import { beforeEach, describe, expect, it, vi } from "vitest";
import { clearScreen, find, press, show } from "../test/screen";
import { p3 } from "./api";
import { ScoutPage } from "./ScoutPage";

const status = (running: boolean) => ({ running, session_id: running ? "s1" : null, threshold: 72, last_params: null, recent: [] });
const open = () => show(<ScoutPage startOpen go={() => undefined} />);

beforeEach(clearScreen);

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
