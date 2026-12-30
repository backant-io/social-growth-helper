import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { learningApi } from "../../learning/api";
import { api } from "../../lib/api";
import { DEFAULT_AUTO_DM_SETTINGS } from "../../lib/autoDm";
import * as autoDmApiModule from "../../lib/autoDmApi";
import * as creatorApiModule from "../../lib/creatorApi";
import * as growthApiModule from "../../lib/growthApi";
import type { SettingsTab } from "../../lib/place";
import type { BrowserInfo, RulesStatus } from "../../lib/types";
import { p3 } from "../../phase3/api";
import { clearElementsOnly, clearScreen, find, press, settle, show, type } from "../../test/screen";
import { InboxPage } from "../inbox/InboxPage";
import { SettingsPage } from "../SettingsPage";
import { WritingSettings } from "./WritingSettings";

const LOCKED = new Error("storage error: database is locked");
const text = () => document.body.textContent ?? "";
const RULES: RulesStatus = { current_version: 1, acknowledged_version: 1, acknowledged_at: "", acknowledged: true };
const open = (tab: SettingsTab) => show(<SettingsPage tab={tab} go={() => undefined} rules={RULES} offline={false} onReplayTour={() => undefined} onReadRules={() => undefined} onDataChanged={() => undefined} />);
const valueOf = (name: string) => (find("textbox", name) as HTMLInputElement).value;
const resultNear = (button: string) => find("button", button).parentElement?.textContent;

async function storedGrowth() {
  let stored = await growthApiModule.growthApi().settings();
  const growth = { ...growthApiModule.growthApi(), settings: async () => stored, saveSettings: async (next: typeof stored) => (stored = next) };
  vi.spyOn(growthApiModule, "growthApi").mockReturnValue(growth);
  return { read: () => stored, write: (part: Partial<typeof stored>) => (stored = { ...stored, ...part }) };
}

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
    const growth = await storedGrowth();
    await show(<WritingSettings />);
    await type(find("textbox", "Follows per day"), "12");
    growth.write({ first_hour_notifications: true });
    await press("button", "Save growth limits");
    expect(growth.read()).toMatchObject({ follow_daily_cap: 12, first_hour_notifications: true });
  });

  it("does not change the notification setting with the defaults for profiles", async () => {
    const growth = await storedGrowth();
    growth.write({ first_hour_notifications: true, follow_daily_cap: 12 });
    await show(<WritingSettings />);
    await press("button", "Use the defaults", find("region", "Profiles"));
    await press("button", "Save growth limits");
    expect(growth.read()).toMatchObject({ follow_daily_cap: 10, first_hour_notifications: true });
  });

  it("does not change the limits for profiles when a notification is changed on the same page", async () => {
    const growth = await storedGrowth();
    await open("advanced");
    await type(find("textbox", "Follows per day", find("region", "Profiles")), "12");
    await press("button", "Save growth limits");
    await act(async () => find("textbox", "New replies in the first hour after your post").click());
    await settle();
    expect(growth.read()).toMatchObject({ follow_daily_cap: 12, first_hour_notifications: true });
  });

  it("keeps the notifications that the user changes one after the other", async () => {
    await p3.setNotifications({ enabled: true, scout_done: true, publish_done: true, publish_failed: true, attention: true, queue_due: true });
    await open("advanced");
    await act(async () => {
      find("textbox", "Scout finished and found posts").click();
      find("textbox", "A post or a reply is on X").click();
      find("textbox", "The time of a post in your queue has come").click();
    });
    await settle();
    expect(await p3.notifications()).toMatchObject({ scout_done: false, publish_done: false, publish_failed: true, queue_due: false });
  });

  it("does not turn messages off again with a limit that the user typed before", async () => {
    let stored = { ...DEFAULT_AUTO_DM_SETTINGS };
    const works = autoDmApiModule.autoDmApi();
    const queue = async () => ({ ...(await works.queue()), settings: stored });
    vi.spyOn(autoDmApiModule, "autoDmApi").mockReturnValue({ ...works, settings: async () => stored, queue, saveSettings: async (next) => (stored = next) });
    await show(<WritingSettings />);
    await type(find("textbox", "Messages per day"), "7");
    await clearElementsOnly();
    await show(<InboxPage tab="messages" go={() => undefined} onChanged={() => undefined} />);
    await press("button", "Turn on messages");
    await clearElementsOnly();
    await show(<WritingSettings />);
    expect(valueOf("Messages per day")).toBe("7");
    await press("button", "Save messages");
    expect(stored).toEqual({ enabled: true, daily_cap: 7 });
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

  const stored = { niche_topics: ["rust"], prefer_accounts: [], avoid_accounts: [], languages: ["en"] };

  it.each([
    ["a different field", "Accounts to avoid", "@spam_account", ["rust", "local-first"]],
    ["the same field", "Niche topics", "rust, ai", ["rust", "ai", "local-first"]],
  ])("keeps a topic that Discover added after the user typed in %s", async (_, field, typed, topics) => {
    await api.savePreferences(stored);
    await open("general");
    await type(find("textbox", field), typed);
    await clearElementsOnly();
    await api.savePreferences({ ...stored, niche_topics: ["rust", "local-first"] });
    await open("general");
    await press("button", "Save preferences");
    expect((await api.getPreferences()).niche_topics).toEqual(topics);
    expect(valueOf("Niche topics")).toBe(topics.join(", "));
  });

  it("keeps the comma that the user types between two topics", async () => {
    await api.savePreferences(stored);
    await open("general");
    await type(find("textbox", "Niche topics"), "rust, ");
    expect(valueOf("Niche topics")).toBe("rust, ");
  });

  it("shows and keeps what was saved, also when the values cannot be read after that", async () => {
    await api.savePreferences(stored);
    await open("general");
    const save = api.savePreferences.bind(api);
    vi.spyOn(api, "savePreferences").mockImplementationOnce(async (next) => {
      vi.spyOn(api, "getPreferences").mockRejectedValueOnce(LOCKED);
      return save(next);
    });
    await type(find("textbox", "Niche topics"), "rust, ai");
    await press("button", "Save preferences");
    expect(text()).toContain("Saved.");
    expect(valueOf("Niche topics")).toBe("rust, ai");
    vi.spyOn(api, "getPreferences").mockRestore();
    await type(find("textbox", "Accounts to avoid"), "@spam_account");
    await press("button", "Save preferences");
    expect(await api.getPreferences()).toEqual({ ...stored, niche_topics: ["rust", "ai"], avoid_accounts: ["spam_account"] });
  });
});

describe("the X window in Settings", () => {
  const BROWSER: BrowserInfo = { install: { path: "/chrome", kind: "chrome", from_override: false }, problem: null, override_path: null, running: false, version_check: null, display_server: "macos", placement_hint: null, x_logged_in: false, profile_dir: "" };

  afterEach(() => vi.useRealTimers());

  it("is read again only while the user signs in, and when the user comes back to the app", async () => {
    vi.useFakeTimers();
    const read = vi.spyOn(api, "browserInfo").mockResolvedValue(BROWSER);
    const wait = async (ms: number) => {
      await act(async () => vi.advanceTimersByTimeAsync(ms));
      await settle();
    };
    const comeBack = async () => {
      await act(async () => window.dispatchEvent(new Event("focus")));
      await settle();
    };
    await open("general");
    await wait(60_000);
    expect(read).toHaveBeenCalledTimes(1);

    read.mockResolvedValue({ ...BROWSER, running: true });
    await comeBack();
    expect(text()).toContain("The X window is open. Sign in there.");
    read.mockResolvedValue({ ...BROWSER, running: true, x_logged_in: true });
    await wait(2000);
    expect(text()).not.toContain("Sign in there.");

    const before = read.mock.calls.length;
    await wait(60_000);
    expect(read.mock.calls.length).toBeLessThanOrEqual(before + 1);
    read.mockResolvedValue({ ...BROWSER, x_logged_in: true });
    await comeBack();
    expect(find("button", "Open the X window").matches(":disabled")).toBe(false);
  });

  it("keeps a typed browser path when the user opens a different tab", async () => {
    await open("general");
    await type(find("textbox", "Browser path override"), "/my/chrome");
    await clearElementsOnly();
    await open("general");
    expect(valueOf("Browser path override")).toBe("/my/chrome");
    const save = vi.spyOn(api, "setBrowserPath");
    await press("button", "Save path");
    expect(save).toHaveBeenCalledWith("/my/chrome");
  });
});

describe("Advanced", () => {
  it("has no prompt fields when the prompts could not be read", async () => {
    vi.spyOn(api, "llmListPrompts").mockRejectedValue(LOCKED);
    await open("advanced");
    expect(text()).toContain("The app could not read the AI prompts.");
    expect(text()).not.toContain("Save prompt");
  });

  it("shows the values of an import in the open fields, and not the old or the typed ones", async () => {
    const limits = await p3.setPacing({ ...(await p3.pacing()), reply: 40, like: 50 });
    const result = await learningApi.importData("/tmp/export.zip");
    vi.spyOn(learningApi, "pickImportFile").mockResolvedValue("/tmp/export.zip");
    vi.spyOn(learningApi, "importData").mockImplementation(async () => {
      await p3.setPacing({ ...limits, reply: 25, like: 12 });
      return result;
    });
    await open("advanced");
    await type(find("textbox", "Likes per day"), "77");
    await press("button", "Choose a file");
    await press("button", "Replace my data");
    expect([valueOf("Replies per day"), valueOf("Likes per day")]).toEqual(["25", "12"]);
    expect(resultNear("Save limits")).not.toContain("Not saved yet.");
    expect(text()).toContain("Imported");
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

  it("keeps a prompt that the user changed while the save was in work", async () => {
    await open("advanced");
    const save = api.llmSavePromptOverride.bind(api);
    vi.spyOn(api, "llmSavePromptOverride").mockImplementation(async (...prompt) => {
      await type(find("textbox", "System prompt"), "Second.");
      return save(...prompt);
    });
    await type(find("textbox", "System prompt"), "First.");
    await press("button", "Save prompt");
    expect((await api.llmListPrompts()).find((prompt) => prompt.task_type === "reply_drafting")?.system_prompt).toBe("First.");
    expect(valueOf("System prompt")).toBe("Second.");
    await clearElementsOnly();
    await open("advanced");
    expect(valueOf("System prompt")).toBe("Second.");
  });

  it("shows the built-in prompt after the user selects it", async () => {
    await open("advanced");
    const builtIn = valueOf("System prompt");
    await type(find("textbox", "System prompt"), "First.");
    await press("button", "Save prompt");
    await press("button", "Use the built-in prompt");
    expect(valueOf("System prompt")).toBe(builtIn);
    expect(document.body.textContent).not.toContain("Use the built-in prompt");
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
