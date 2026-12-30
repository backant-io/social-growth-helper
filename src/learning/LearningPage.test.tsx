import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { clearScreen, find, press, show } from "../test/screen";
import { learningApi } from "./api";
import { LearningPage } from "./LearningPage";
import type { Insight, LearningOverview, ReflectionSummary } from "./types";

const MISSING = "2 of 180 replies have a view count from 24 hours or more after the reply. Learning needs 10.";

const run: ReflectionSummary = {
  run_id: "r",
  mode: "deep",
  published_items: 180,
  min_sample: 30,
  low_confidence: false,
  insights_created: 0,
  used_llm: false,
  note: MISSING,
  started_at: "2026-11-26T09:00:00Z",
};

describe("Learning without a suggestion", () => {
  let host: HTMLElement;
  let root: Root;
  let overview: LearningOverview;
  let suggestions: Insight[];

  beforeEach(async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const base = await learningApi.overview();
    suggestions = base.proposed;
    overview = { ...base, proposed: [], signals: { ...base.signals, examined: null, missing: [MISSING], last_run: run } };
    vi.spyOn(learningApi, "overview").mockImplementation(async () => overview);
    vi.spyOn(learningApi, "reflect").mockResolvedValue(run);
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  const text = () => host.textContent ?? "";
  const click = async (label: string) => {
    const button = Array.from(host.querySelectorAll("button")).find((b) => b.textContent === label);
    if (!button) throw new Error(`there is no button ${label}`);
    await act(async () => button.click());
  };

  it("says which data is missing, one time", async () => {
    await act(async () => root.render(<LearningPage />));
    expect(text()).toContain("Not enough data yet");
    expect(text().split(MISSING)).toHaveLength(2);

    await click("Look for suggestions");
    expect(learningApi.reflect).toHaveBeenCalledWith("deep");
    expect(text().split(MISSING)).toHaveLength(2);
  });

  it("keeps the reason on the page after the last suggestion is rejected", async () => {
    const empty = overview;
    overview = { ...overview, proposed: suggestions.slice(0, 1) };
    vi.spyOn(learningApi, "reject").mockImplementation(async () => {
      overview = empty;
    });
    await act(async () => root.render(<LearningPage />));
    expect(text()).not.toContain(MISSING);
    await click("Reject");
    expect(text()).toContain("Rejected. This suggestion will not come back.");
    expect(text().split(MISSING)).toHaveLength(2);
  });

  it("says that the results show no new pattern when they are complete, and what else is missing", async () => {
    const examined = "No new pattern in the results of 180 replies.";
    const edits = "You changed 0 of 180 drafts.";
    overview = { ...overview, signals: { ...overview.signals, examined, missing: [edits] } };
    await act(async () => root.render(<LearningPage />));
    expect(text()).toContain("Nothing to review");
    expect(text()).not.toContain("Not enough data yet");
    expect(text()).toMatch(/results of 180 replies\. Last checked .+2026\. You changed 0 of 180 drafts\./);
  });
});

it("goes back to an old rubric only after a question in an own dialog", async () => {
  await clearScreen();
  const confirm = vi.spyOn(window, "confirm").mockImplementation(() => false);
  const old = { kind: "rubric" as const, version: 1, lines: [], insight_id: null, is_active: false, created_at: "2026-11-20T09:00:00Z", diff: [] };
  vi.spyOn(learningApi, "rubricVersions").mockResolvedValue([{ ...old, version: 2, is_active: true }, old]);
  const goBack = vi.spyOn(learningApi, "rollbackRubric").mockResolvedValue();
  await show(<LearningPage />);
  await press("button", "Roll back to this");
  await press("button", "Cancel", find("dialog", "Go back to version 1?"));
  expect(goBack).not.toHaveBeenCalled();
  await press("button", "Roll back to this");
  await press("button", "Go back", find("dialog", "Go back to version 1?"));
  expect(goBack).toHaveBeenCalledWith(1);
  expect(document.body.textContent).toContain("Rolled back to version 1.");
  expect(confirm).not.toHaveBeenCalled();
  await clearScreen();
  vi.restoreAllMocks();
});
