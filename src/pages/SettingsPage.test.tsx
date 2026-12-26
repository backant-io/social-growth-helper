import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../App";
import { learningApi } from "../learning/api";
import { api } from "../lib/api";
import { inboxApi } from "../lib/inboxApi";
import type { ProviderHealth } from "../lib/types";
import { p3 } from "../phase3/api";
import { clearScreen, find, key, press, show, type } from "../test/screen";
import { resetCompose } from "./write/compose";

const FILE = "/Users/tester/Downloads/export.zip";

const badges = () => [...document.querySelectorAll('nav[aria-label="Main"] button')].map((button) => button.textContent ?? "").filter((text) => /\d/.test(text));
const accountLine = () => [...document.querySelectorAll("li")].map((line) => line.textContent ?? "").find((text) => text.startsWith("Anthropic "));

async function openSettings() {
  await key(document.body, { key: "8", metaKey: true });
}

async function importAnExport() {
  await press("tab", "Advanced");
  await press("button", "Choose a file");
  await press("button", "Replace my data");
}

beforeEach(async () => {
  await clearScreen();
  resetCompose();
  await api.acknowledgeRules(1, true);
  await api.completeTour();
});

afterEach(() => vi.restoreAllMocks());

describe("Settings after an import", () => {
  it("shows the imported data in each field, so that Save does not write the data from before again", async () => {
    let stored = ["old_one"];
    vi.spyOn(p3, "watchlist").mockImplementation(async () => stored);
    const save = vi.spyOn(p3, "setWatchlist").mockImplementation(async (handles) => handles);
    const summary = await learningApi.importData(FILE);
    vi.spyOn(learningApi, "importData").mockImplementation(async () => {
      stored = ["rust_ben", "maker_ana"];
      return summary;
    });
    await show(<App />);
    await openSettings();
    await importAnExport();

    const field = find("textbox", "Watchlist handles");
    expect(field).toHaveProperty("value", "rust_ben, maker_ana");
    await type(field, "rust_ben, maker_ana, new_one");
    await press("button", "Save watchlist");
    expect(save).toHaveBeenCalledWith(["rust_ben", "maker_ana", "new_one"]);
    expect(document.body.textContent).toContain(`Imported ${summary.rows} records.`);
  });

  it("shows that an AI account needs its key again, and counts only the answers and suggestions of the new data", async () => {
    const connected = await api.llmSaveApiKeyProvider("anthropic_api", null, "sk-ant-preview-key");
    let status: ProviderHealth = "connected";
    let people = await inboxApi().list();
    let suggestions = 3;
    vi.spyOn(api, "llmListProviders").mockImplementation(async () => [{ ...connected, status, has_secret: status === "connected" }]);
    vi.spyOn(inboxApi(), "list").mockImplementation(async () => people);
    vi.spyOn(learningApi, "proposedCount").mockImplementation(async () => suggestions);
    const summary = await learningApi.importData(FILE);
    vi.spyOn(learningApi, "importData").mockImplementation(async () => {
      [status, people, suggestions] = ["needs_key", [], 1];
      return summary;
    });
    await show(<App />);
    await openSettings();
    expect(badges()).toHaveLength(2);
    await press("tab", "AI models");
    expect(accountLine()).toContain("Connected");

    await importAnExport();

    expect(badges()).toEqual([expect.stringContaining("Voice")]);
    expect(badges()[0]).toContain("1");
    await press("tab", "AI models");
    expect(accountLine()).toContain("Needs your key or login again");
    expect(accountLine()).not.toContain("undefined");
  });
});
