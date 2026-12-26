import { act } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../../lib/api";
import * as creatorApiModule from "../../lib/creatorApi";
import * as growthApiModule from "../../lib/growthApi";
import type { SettingsTab } from "../../lib/place";
import { p3 } from "../../phase3/api";
import { clearElementsOnly, clearScreen, find, press, show, type } from "../../test/screen";
import { SettingsPage } from "../SettingsPage";
import { WritingSettings } from "./WritingSettings";

const LOCKED = new Error("storage error: database is locked");
const text = () => document.body.textContent ?? "";
const open = (tab: SettingsTab) => show(<SettingsPage tab={tab} go={() => undefined} rules={null} offline={false} onReplayTour={() => undefined} onReadRules={() => undefined} onDataChanged={() => undefined} />);
const valueOf = (name: string) => (find("textbox", name) as HTMLInputElement).value;
const resultNear = (button: string) => find("button", button).parentElement?.textContent;

beforeEach(async () => {
  await clearScreen();
  vi.restoreAllMocks();
});

describe("a save in Settings", () => {
  it("says next to the button that a refused limit is not saved", async () => {
    await show(<WritingSettings />);
    await type(find("textbox", "Messages per day"), "50");
    expect(resultNear("Save messages")).toContain("Not saved yet.");
    await press("button", "Save messages");
    expect(resultNear("Save messages")).toContain("Not saved: the messages per day must be between 1 and 20");
    await type(find("textbox", "Messages per day"), "7");
    await press("button", "Save messages");
    expect(resultNear("Save messages")).toContain("Saved.");
    expect(resultNear("Save growth limits")).not.toContain("Saved.");
  });

  it("does not change the notification setting when the limits for profiles are saved", async () => {
    let stored = await growthApiModule.growthApi().settings();
    const growth = { ...growthApiModule.growthApi(), settings: async () => stored, saveSettings: async (next: typeof stored) => (stored = next) };
    vi.spyOn(growthApiModule, "growthApi").mockReturnValue(growth);
    await show(<WritingSettings />);
    await type(find("textbox", "Follows per day"), "12");
    stored = { ...stored, first_hour_notifications: true };
    await press("button", "Save growth limits");
    expect(stored).toMatchObject({ follow_daily_cap: 12, first_hour_notifications: true });
  });
});

describe("Scout preferences", () => {
  it("cannot replace the stored topics when they could not be read", async () => {
    const read = vi.spyOn(api, "getPreferences").mockRejectedValue(LOCKED);
    const save = vi.spyOn(api, "savePreferences");
    await open("general");
    expect(text()).toContain("The app could not read your preferences.");
    expect(text()).not.toContain("Save preferences");
    read.mockResolvedValue({ niche_topics: ["rust"], prefer_accounts: [], avoid_accounts: [], languages: ["en"] });
    await press("button", "Try again");
    await type(find("textbox", "Accounts to avoid"), "@spam_account");
    await press("button", "Save preferences");
    expect(save).toHaveBeenCalledWith({ niche_topics: ["rust"], prefer_accounts: [], avoid_accounts: ["spam_account"], languages: ["en"] });
  });

  it("keeps a typed text when the user leaves the page", async () => {
    await open("general");
    await type(find("textbox", "Accounts to avoid"), "@spam_account");
    await clearElementsOnly();
    await open("general");
    expect(valueOf("Accounts to avoid")).toBe("@spam_account");
    expect(text()).toContain("Not saved yet.");
  });
});

describe("Advanced", () => {
  it("has no prompt fields when the prompts could not be read", async () => {
    vi.spyOn(api, "llmListPrompts").mockRejectedValue(LOCKED);
    await open("advanced");
    expect(text()).toContain("The app could not read the AI prompts.");
    expect(text()).not.toContain("Save prompt");
  });

  it("keeps a typed prompt for its task only", async () => {
    await open("advanced");
    await type(find("textbox", "System prompt"), "Answer in one sentence.");
    const task = document.querySelector<HTMLSelectElement>("select");
    const select = (value: string) =>
      act(async () => {
        if (task) task.value = value;
        task?.dispatchEvent(new Event("change", { bubbles: true }));
      });
    await select("post_scoring");
    expect(valueOf("System prompt")).not.toBe("Answer in one sentence.");
    await select("reply_drafting");
    expect(valueOf("System prompt")).toBe("Answer in one sentence.");
  });

  it("shows problems and not health", async () => {
    await open("advanced");
    expect(text()).toContain("No AI requests yet.");
    for (const health of ["0 used", "Secret storage", "Watchlist"]) expect(text()).not.toContain(health);
    await clearElementsOnly();
    vi.spyOn(api, "secretsStatus").mockResolvedValue({ platform: "linux", available: false, backend: "file", issue: "The folder is read-only.", guide: null });
    await open("advanced");
    expect(text()).toContain("The app cannot store your keys. The folder is read-only.");
  });

  it("gives each section a title, and has all notifications in one", async () => {
    vi.spyOn(p3, "pacingUsage").mockResolvedValue([{ action: "like", used_24h: 3, cap: 0 }]);
    await open("advanced");
    const titles = [...document.querySelectorAll("main h2, section > h2")].map((title) => title.textContent);
    for (const title of ["AI prompts", "Daily limits", "Notifications", "Screenshots"]) expect(titles).toContain(title);
    expect(text()).toContain("Likes per day, 3 used");
    const section = document.querySelector('[aria-labelledby="notify-h"]');
    expect(section?.textContent).toContain("New replies in the first hour after your post");
  });
});

it("reads the thresholds again after a failure", async () => {
  const works = creatorApiModule.creatorApi();
  const broken = { ...works, thresholds: vi.fn(works.thresholds).mockRejectedValueOnce(LOCKED) };
  vi.spyOn(creatorApiModule, "creatorApi").mockReturnValue(broken);
  await show(<WritingSettings />);
  expect(text()).toContain("The app could not read the limits for viral posts.");
  await press("button", "Try again");
  find("button", "Save thresholds");
});
