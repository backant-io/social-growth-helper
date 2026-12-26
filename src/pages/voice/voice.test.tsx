import { beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../../lib/api";
import type { VoiceTab } from "../../lib/place";
import { p3 } from "../../phase3/api";
import { clearElementsOnly, clearScreen, find, press, show, type } from "../../test/screen";
import { VoicePage } from "./VoicePage";

const MINE = "My text that took ten minutes";
const text = () => document.body.textContent ?? "";
const valueOf = (name: string | RegExp) => (find("textbox", name) as HTMLTextAreaElement).value;

async function open(tab: VoiceTab) {
  await clearElementsOnly();
  await show(<VoicePage tab={tab} go={() => undefined} suggestions={0} onSuggestions={() => undefined} />);
}

beforeEach(async () => {
  await clearScreen();
  vi.restoreAllMocks();
});

describe("text in Voice", () => {
  it.each([
    ["guide", /^How you write/],
    ["replies", "Reply system prompt"],
    ["examples", "Example text"],
  ] as const)("stays in the tab %s when the user opens a different one", async (tab, field) => {
    await open(tab);
    await type(find("textbox", field), MINE);
    await open("suggestions");
    await open(tab);
    expect(valueOf(field)).toBe(MINE);
  });

  it("saves a word that the user typed and did not add, and says so next to the button", async () => {
    await open("guide");
    await type(find("textbox", "Never write"), "synergy");
    await press("button", "Save");
    expect((await api.styleGetActiveGuide()).banned_patterns).toContain("synergy");
    expect(find("button", "Remove synergy")).toBeTruthy();
    expect(valueOf("Never write")).toBe("");
    expect(find("button", "Save").parentElement?.textContent).toContain("Saved as version 1.");
  });

  it("keeps a text that the user changed while the save was in work", async () => {
    await open("guide");
    await type(find("textbox", /^How you write/), "First text.");
    const save = api.styleSaveGuideVersion.bind(api);
    vi.spyOn(api, "styleSaveGuideVersion").mockImplementation(async (input) => {
      await type(find("textbox", /^How you write/), "Second text.");
      return save(input);
    });
    await press("button", "Save");
    expect((await api.styleGetActiveGuide()).free_text_guide).toBe("First text.");
    expect(valueOf(/^How you write/)).toBe("Second text.");
  });

  it("is empty again after the example is added", async () => {
    await open("examples");
    await type(find("textbox", "Example text"), MINE);
    await press("button", "Add");
    expect(valueOf("Example text")).toBe("");
    expect(text()).toContain(MINE);
  });
});

it("does not say which reply prompt is in use when it could not be read", async () => {
  const read = vi.spyOn(p3, "replyVoiceGet").mockRejectedValueOnce(new Error("storage error: database is locked"));
  await open("replies");
  expect(text()).toContain("The app could not read your reply prompt.");
  expect(text()).not.toContain("prompt is in use");
  read.mockRestore();
  await press("button", "Try again");
  expect(text()).toContain("The built-in prompt is in use.");
});
