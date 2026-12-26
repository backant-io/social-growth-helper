import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { analyticsApi } from "../analytics/api";
import { BrowserStateBanner } from "../components/BrowserStateBanner";
import { OfflineBanner } from "../components/OfflineBanner";
import { api } from "../lib/api";
import * as growthApiModule from "../lib/growthApi";
import { p3 } from "../phase3/api";
import type { ModelProblem } from "../phase3/types";
import { clearScreen, press, show } from "../test/screen";
import { AnalyticsSection } from "./analytics/AnalyticsSection";
import { LibraryView } from "./discover/LibraryView";
import { WritePage } from "./write/WritePage";

const text = () => document.body.textContent ?? "";
const buttons = () => [...document.querySelectorAll("button")].map((button) => button.textContent);

beforeEach(async () => {
  await clearScreen();
  vi.restoreAllMocks();
});

describe("a page without data", () => {
  it("has one action in Analytics, and nothing to customize", async () => {
    const full = await analyticsApi.getDashboard();
    vi.spyOn(analyticsApi, "getDashboard").mockResolvedValue({ ...full, period_overview: null, activity_summary: undefined, widgets: [] });
    const go = vi.fn();
    await show(<AnalyticsSection tab="numbers" go={go} />);
    expect(text()).toContain("Nothing here yet");
    expect(buttons()).not.toContain("Customize");
    expect(buttons()).not.toContain("Write a post");
    await press("button", "Open Scout");
    expect(go).toHaveBeenCalledWith({ section: "scout", setup: false });
  });

  it("says in the Library what to do, with the shared empty block", async () => {
    const works = growthApiModule.growthApi();
    vi.spyOn(growthApiModule, "growthApi").mockReturnValue({ ...works, libraryList: async () => [], libraryPicked: async () => ({ picks: [], used_ai: false, message: null }) });
    await show(<LibraryView onStart={() => undefined} />);
    expect(text()).toContain("No saved posts yet");
  });
});

describe("the messages above the page", () => {
  it("have one style and say in one sentence what works without internet", async () => {
    expect(renderToStaticMarkup(<OfflineBanner offline={false} />)).toBe("");
    await show(<OfflineBanner offline />);
    expect(text()).toBe("You are offline. You can write, but not post.");
    const offlineStyle = document.querySelector("[role=status]")?.className;
    await clearScreen();
    vi.spyOn(api, "browserStatus").mockResolvedValue({ state: "logged_out", message: "You are logged out of X. Sign in to X in the X window.", job: null, can_restart_job: false });
    await show(<BrowserStateBanner />);
    expect(text()).toContain("X needs you. You are logged out of X. Sign in to X in the X window.");
    expect(document.querySelector("[role=status]")?.className).toBe(offlineStyle);
  });
});

it("Write says why no draft comes when the AI for posts does not work", async () => {
  const problem: ModelProblem = { message: "Claude Code does not answer.", fix: "open_models", account_id: "a" };
  const read = vi.spyOn(p3, "taskProblem").mockResolvedValue(problem);
  const go = vi.fn();
  await show(<WritePage tab="write" go={go} />);
  expect(read).toHaveBeenCalledWith("ogc_generation");
  expect(text()).toContain(problem.message);
  await press("button", "Open AI models");
  expect(go).toHaveBeenCalledWith({ section: "settings", tab: "models" });
});
