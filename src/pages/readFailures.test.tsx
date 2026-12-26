import { act, type ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => () => undefined }) }));

import { NeedsAnswerStrip } from "../components/NeedsAnswerStrip";
import { refreshNeedsAnswer } from "../lib/needsAnswer";
import { ScoutPage } from "../phase3/ScoutPage";
import { clearScreen, press, settle, show } from "../test/screen";
import { AnalyticsSection } from "./analytics/AnalyticsSection";
import { DiscoverPage } from "./discover/DiscoverPage";
import { InboxPage } from "./inbox/InboxPage";
import { SettingsPage } from "./SettingsPage";
import { TodayPage } from "./today/TodayPage";
import { VoicePage } from "./voice/VoicePage";
import { WritePage } from "./write/WritePage";

const RAW = "storage error: database is locked (code 5)";
const go = () => undefined;
const nothing = () => undefined;
const settings = { go, rules: null, offline: false, onReplayTour: nothing, onReadRules: nothing, onDataChanged: nothing };

const PAGES: Array<[string, ReactNode]> = [
  ["Today", <TodayPage go={go} isSetupOpen={false} onSetup={nothing} />],
  ["Scout", <ScoutPage startOpen={false} go={go} />],
  ["Write", <WritePage tab="write" go={go} />],
  ["Queue", <WritePage tab="queue" go={go} />],
  ["Drafts", <WritePage tab="drafts" go={go} />],
  ["Inbox, replies", <InboxPage tab="replies" go={go} onChanged={nothing} />],
  ["Inbox, messages", <InboxPage tab="messages" go={go} onChanged={nothing} />],
  ["Viral posts", <DiscoverPage tab="viral" go={go} />],
  ["Library", <DiscoverPage tab="library" go={go} />],
  ["Profiles", <DiscoverPage tab="profiles" go={go} />],
  ["Research", <DiscoverPage tab="research" go={go} />],
  ["Numbers", <AnalyticsSection tab="numbers" go={go} />],
  ["What worked", <AnalyticsSection tab="worked" go={go} />],
  ["Your voice", <VoicePage tab="guide" go={go} suggestions={0} onSuggestions={nothing} />],
  ["Voice, replies", <VoicePage tab="replies" go={go} suggestions={0} onSuggestions={nothing} />],
  ["Examples", <VoicePage tab="examples" go={go} suggestions={0} onSuggestions={nothing} />],
  ["Suggestions", <VoicePage tab="suggestions" go={go} suggestions={0} onSuggestions={nothing} />],
  ["Settings, general", <SettingsPage tab="general" {...settings} />],
  ["AI models", <SettingsPage tab="models" {...settings} />],
  ["Activity", <SettingsPage tab="activity" {...settings} />],
  ["Advanced", <SettingsPage tab="advanced" {...settings} />],
];

beforeEach(async () => {
  await clearScreen();
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  invoke.mockReset();
  invoke.mockRejectedValue(RAW);
});

afterEach(() => vi.unstubAllGlobals());

describe("a page that cannot read its data", () => {
  it.each(PAGES)("%s says so in plain words, has Try again, and does not load for ever", async (_, page) => {
    await show(page);
    await act(async () => vi.dynamicImportSettled());
    await settle();
    expect(document.body.textContent).toMatch(/The app could not read [^.]+\.Try again/);
    expect(document.body.textContent).not.toContain(RAW);
    expect(document.querySelector(".animate-pulse")).toBeNull();
    const before = invoke.mock.calls.length;
    await press("button", "Try again");
    expect(invoke.mock.calls.length).toBeGreaterThan(before);
  });

  it("uses the same words for the posts that need an answer", async () => {
    await show(<NeedsAnswerStrip />);
    await act(async () => refreshNeedsAnswer());
    expect(document.body.textContent).toBe("The app could not read the posts that need your answer.Try again");
  });
});
