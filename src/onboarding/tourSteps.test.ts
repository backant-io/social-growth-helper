import { describe, expect, it } from "vitest";
import { SECTIONS } from "../components/sections";
import { TASK_METAS, type TaskModelRoute } from "../lib/types";
import { browserHint, providerHint, TOUR_STEPS, wizardOrder } from "./tourSteps";

const routes = (unset: string[] = []): TaskModelRoute[] =>
  TASK_METAS.map(({ id }) => ({ task_type: id, provider_account_id: unset.includes(id) ? null : "a", model_id: unset.includes(id) ? null : "m", reasoning_effort: null, temperature: null, fallback_account_id: null, fallback_model_id: null, max_calls_per_hour: null, updated_at: "" }));

const kinds = (acknowledged?: boolean) => wizardOrder(acknowledged).map((s) => s.kind).filter((kind) => kind !== "tour");

describe("wizard order", () => {
  it("shows the tour, then the rules, then the setup, and ends with the first session", () => {
    const order = wizardOrder();
    expect(order.slice(0, TOUR_STEPS.length).every((s) => s.kind === "tour")).toBe(true);
    expect(kinds()).toEqual(["rules", "preferences", "browser", "providers", "style", "ready"]);
  });

  it("leaves out the rules step when it was already acknowledged", () => {
    expect(kinds(true)[0]).toBe("preferences");
  });
});

describe("tour content", () => {
  it("shows each page of the sidebar one time, in the same order", () => {
    expect(TOUR_STEPS.map((s) => s.id)).toEqual(SECTIONS.map((s) => s.id));
    for (const s of TOUR_STEPS) expect([s.target, s.place.section]).toEqual([`nav-${s.id}`, s.id]);
  });

  it("tells the user that nothing goes out without a click", () => {
    expect(TOUR_STEPS.find((s) => s.id === "scout")?.body).toContain("sends nothing without your click");
  });
});

describe("guided setup steps", () => {
  const chrome = { install: {}, running: false, x_logged_in: false };

  it("is done with X only after the sign-in", () => {
    expect(browserHint(null, true).done).toBe(false);
    expect(browserHint({ ...chrome, install: null }, true)).toMatchObject({ done: false, text: expect.stringContaining("Install Google Chrome") });
    expect(browserHint(chrome, false).text).toContain("Confirm the rules first");
    expect(browserHint(chrome, true)).toMatchObject({ done: false, text: expect.stringContaining("Open the X window") });
    expect(browserHint({ ...chrome, running: true }, true).text).toContain("Sign in there");
    expect(browserHint({ ...chrome, x_logged_in: true }, true)).toEqual({ done: true, text: "You are signed in to X." });
  });

  it("is done with the AI after one connection", () => {
    expect(providerHint([{ status: "disconnected" }], routes()).done).toBe(false);
    expect(providerHint([{ status: "connected" }], routes())).toEqual({ done: true, text: "Connected. A model is set for each task." });
  });

  it("names the tasks that have no model, because one account cannot do each task", () => {
    expect(providerHint([{ status: "connected" }], routes(["browser_navigation"]))).toEqual({ done: true, text: "Connected. No model yet for: Buttons on X." });
  });

  it("does not promise a setup in the last card, because a replayed tour has none", () => {
    expect(TOUR_STEPS.at(-1)?.body).not.toContain("setup");
  });
});
