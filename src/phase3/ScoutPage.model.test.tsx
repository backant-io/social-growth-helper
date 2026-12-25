import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { p3 } from "./api";
import { ScoutPage } from "./ScoutPage";
import type { ModelProblem } from "./types";

const problem: ModelProblem = { message: "Claude does not answer.", fix: "try_again", account_id: "a" };

afterEach(() => vi.restoreAllMocks());

it("shows one message with one action when no model can write the drafts", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  let isBroken = false;
  const open = p3.draftOpen.bind(p3);
  vi.spyOn(p3, "completionStatus").mockImplementation(async () => ({ scoring: true, drafting: true, browser_navigation: true, problem: isBroken ? problem : null }));
  vi.spyOn(p3, "draftOpen").mockImplementation(async (id) => ({ ...(await open(id)), edited_text: "", variants: [] }));
  vi.spyOn(p3, "draftGenerate").mockImplementation(async () => {
    isBroken = true;
    throw new Error("model call failed: 503");
  });

  const host = document.createElement("div");
  const root = createRoot(host);
  await act(async () => root.render(<ScoutPage onGoToSettings={() => undefined} />));
  await act(async () => vi.waitFor(() => expect(host.querySelector('[data-testid="scout-help"]')).not.toBeNull()));

  expect(host.querySelectorAll("textarea").length).toBeGreaterThan(1);
  expect(host.textContent?.split(problem.message)).toHaveLength(2);
  expect(host.textContent).not.toContain("model call failed");
  expect(host.querySelector('[data-testid="scout-help"] button')?.textContent).toBe("Try again");
  await act(async () => root.unmount());
});
