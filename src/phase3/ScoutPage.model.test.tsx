import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { p3 } from "./api";
import { ScoutPage } from "./ScoutPage";
import type { ModelProblem } from "./types";

const problem: ModelProblem = { message: "Claude does not answer.", fix: "try_again", account_id: "a" };

afterEach(() => vi.restoreAllMocks());

function emptyDrafts() {
  const open = p3.draftOpen.bind(p3);
  vi.spyOn(p3, "draftOpen").mockImplementation(async (id) => ({ ...(await open(id)), edited_text: "", variants: [] }));
}

const newReplyButtons = (host: HTMLElement) => [...host.querySelectorAll<HTMLButtonElement>('button[aria-label="Write a new reply"]')];

it("writes the drafts when only the scoring of posts has a problem", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const limit: ModelProblem = { message: "The AI is at the hourly limit that you set.", fix: "open_models", account_id: "a" };
  emptyDrafts();
  vi.spyOn(p3, "completionStatus").mockResolvedValue({ scoring: true, drafting: true, browser_navigation: true, drafting_problem: null, scoring_problem: limit });
  const generate = vi.spyOn(p3, "draftGenerate");

  const host = document.createElement("div");
  const root = createRoot(host);
  await act(async () => root.render(<ScoutPage startOpen={false} go={() => undefined} />));
  await act(async () => vi.waitFor(() => expect(host.querySelector('[data-testid="scout-help"]')).not.toBeNull()));
  const boxes = host.querySelectorAll("textarea").length;
  expect(boxes).toBeGreaterThan(1);
  await act(async () => vi.waitFor(() => expect(generate).toHaveBeenCalledTimes(boxes)));

  expect(host.textContent?.split(limit.message)).toHaveLength(2);
  expect(newReplyButtons(host).filter((button) => button.disabled)).toHaveLength(0);
  await act(async () => root.unmount());
});

it("does not ask for a reply model that the user already chose", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  emptyDrafts();
  vi.spyOn(p3, "completionStatus").mockResolvedValue({ scoring: true, drafting: true, browser_navigation: true, drafting_problem: problem, scoring_problem: problem });
  const generate = vi.spyOn(p3, "draftGenerate").mockRejectedValue(new Error("model call failed: 503"));

  const host = document.createElement("div");
  const root = createRoot(host);
  await act(async () => root.render(<ScoutPage startOpen={false} go={() => undefined} />));
  await act(async () => vi.waitFor(() => expect(newReplyButtons(host).length).toBeGreaterThan(1)));

  expect(generate).not.toHaveBeenCalled();
  expect(newReplyButtons(host).map((button) => [button.title, button.disabled])).toContainEqual(["Write a new reply", false]);
  expect([...host.querySelectorAll("textarea")].map((box) => box.placeholder)).toContain("Post your reply");
  expect(host.textContent?.split(problem.message)).toHaveLength(2);
  await act(async () => newReplyButtons(host)[0].click());
  await act(async () => vi.waitFor(() => expect(generate).toHaveBeenCalledTimes(1)));
  await act(async () => root.unmount());
});

it("shows one message with one action when no model can write the drafts", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  let isBroken = false;
  emptyDrafts();
  vi.spyOn(p3, "completionStatus").mockImplementation(async () => ({ scoring: true, drafting: true, browser_navigation: true, drafting_problem: isBroken ? problem : null, scoring_problem: null }));
  vi.spyOn(p3, "draftGenerate").mockImplementation(async () => {
    isBroken = true;
    throw new Error("model call failed: 503");
  });

  const host = document.createElement("div");
  const root = createRoot(host);
  await act(async () => root.render(<ScoutPage startOpen={false} go={() => undefined} />));
  await act(async () => vi.waitFor(() => expect(host.querySelector('[data-testid="scout-help"]')).not.toBeNull()));

  expect(host.querySelectorAll("textarea").length).toBeGreaterThan(1);
  expect(host.textContent?.split(problem.message)).toHaveLength(2);
  expect(host.textContent).not.toContain("model call failed");
  expect(host.querySelector('[data-testid="scout-help"] button')?.textContent).toBe("Try again");
  await act(async () => root.unmount());
});
