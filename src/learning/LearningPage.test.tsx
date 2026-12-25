import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { learningApi } from "./api";
import { LearningPage } from "./LearningPage";
import type { LearningOverview, ReflectionSummary } from "./types";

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

  beforeEach(async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const base = await learningApi.overview();
    overview = { ...base, proposed: [], signals: { ...base.signals, missing: [MISSING], last_run: run } };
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

  it("says which data is missing, one time", async () => {
    await act(async () => root.render(<LearningPage />));
    expect(text()).toContain("Not enough data yet");
    expect(text().split(MISSING)).toHaveLength(2);

    const reflect = Array.from(host.querySelectorAll("button")).find((b) => b.textContent === "Reflect");
    await act(async () => reflect?.click());
    expect(learningApi.reflect).toHaveBeenCalledWith("deep");
    expect(text().split(MISSING)).toHaveLength(2);
  });

  it("says that the results show no new pattern when the data is complete", async () => {
    overview = { ...overview, signals: { ...overview.signals, missing: [] } };
    await act(async () => root.render(<LearningPage />));
    expect(text()).toContain("Nothing to review");
    expect(text()).toContain("No new pattern in your results.");
  });
});
