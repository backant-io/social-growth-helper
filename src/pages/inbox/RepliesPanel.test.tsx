import { act } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import * as inboxApiModule from "../../lib/inboxApi";
import { createMockInbox } from "../../lib/inboxApi";
import { p3 } from "../../phase3/api";
import type { ModelProblem } from "../../phase3/types";
import { held } from "../../test/fakeScout";
import { clearScreen, find, press, settle, show, type } from "../../test/screen";
import { InboxPage } from "./InboxPage";

let api: ReturnType<typeof createMockInbox>;
const open = () => show(<InboxPage tab="replies" go={() => undefined} onChanged={() => undefined} />);

beforeEach(async () => {
  await clearScreen();
  api = createMockInbox();
  vi.spyOn(inboxApiModule, "inboxApi").mockImplementation(() => api);
});

describe("replies to the user", () => {
  it("takes away a reply that needs no answer", async () => {
    await open();
    await press("button", "Skip this post");
    expect(document.querySelector('[aria-label="Waiting"]')?.textContent).not.toContain("We launched big");
    expect((await api.list()).find((item) => item.id === "in-1")?.status).toBe("dismissed");
  });

  it("says why a skip failed until the next skip works", async () => {
    const works = api.dismiss;
    api = { ...api, dismiss: () => Promise.reject(new Error("The database is locked.")) };
    await open();
    await press("button", "Skip this post");
    expect(document.body.textContent).toContain("The database is locked.");
    api.dismiss = works;
    await press("button", "Skip this post");
    expect(document.body.textContent).not.toContain("The database is locked.");
  });

  it("shows who waits with the own post, and a draft that goes out with one click", async () => {
    await open();
    expect(document.body.textContent).toContain("On your post: Big launch days are a vanity metric.");
    const field = find("textbox", "Your reply") as HTMLTextAreaElement;
    expect(field.value).toBe("Fair point. Our signups came from the third small release, not from the launch day.");
    await press("button", "Reply");
    expect(document.querySelector('[aria-label="Waiting"]')?.textContent).not.toContain("Sara Kim");
    expect(document.body.textContent).toContain("Answered (2)");
  });

  it("puts a new answer below the others while the page is open", async () => {
    const [sara, marc] = await api.list();
    const check = held<number>();
    api = { ...api, list: async () => [marc], check: () => check.promise };
    await open();
    api.list = async () => [sara, marc];
    check.resolve(1);
    await settle();
    expect([...document.querySelectorAll("article span.font-bold")].map((name) => name.textContent)).toEqual(["Marc Lind", "Sara Kim"]);
  });

  it("says one time why no draft comes when the connected AI does not work", async () => {
    const problem: ModelProblem = { message: "Claude Code does not answer.", fix: "open_models", account_id: "a" };
    vi.spyOn(p3, "completionStatus").mockResolvedValue({ scoring: true, drafting: true, browser_navigation: true, drafting_problem: problem, scoring_problem: null });
    const go = vi.fn();
    await show(<InboxPage tab="replies" go={go} onChanged={() => undefined} />);
    expect(document.body.textContent?.split(problem.message)).toHaveLength(2);
    await press("button", "Open AI models");
    expect(go).toHaveBeenCalledWith({ section: "settings", tab: "models" });
  });

  it("reads new mentions one time and shows them", async () => {
    const list = await api.list();
    api = { ...api, list: async () => [] };
    api.check = vi.fn(async () => {
      api.list = async () => list;
      return 2;
    });
    await open();
    expect(api.check).toHaveBeenCalledTimes(1);
    expect(document.querySelector('[aria-label="Waiting"]')?.textContent).toContain("Sara Kim");
  });

  it("gives a skipped person back with the text that the user wrote", async () => {
    const cardOfMarc = () => [...document.querySelectorAll('[aria-label="Waiting"] > li')].find((card) => card.textContent?.includes("Marc Lind"));
    await open();
    await type(find("textbox", "Your reply", cardOfMarc()), "My own long answer to Marc.");
    await press("button", "Skip this post", cardOfMarc());
    expect(cardOfMarc()?.textContent).toBe("Skipped Marc Lind.Undo");
    await press("button", "Undo");
    expect((find("textbox", "Your reply", cardOfMarc()) as HTMLTextAreaElement).value).toBe("My own long answer to Marc.");
    expect(document.body.textContent).not.toContain("Skipped Marc Lind.");
  });

  it("keeps the place of a person at Skip and at Undo", async () => {
    const people = () => [...document.querySelectorAll('[aria-label="Waiting"] > li')].map((card) => ["Sara Kim", "Marc Lind"].find((name) => card.textContent?.includes(name)));
    await open();
    await press("button", "Skip this post");
    expect(people()).toEqual(["Sara Kim", "Marc Lind"]);
    await press("button", "Undo");
    expect(document.querySelectorAll("article")).toHaveLength(2);
    expect(people()).toEqual(["Sara Kim", "Marc Lind"]);
  });

  it("shows the picture of a message, also when the message has no words", async () => {
    const [first] = await api.list();
    const picture = { kind: "image" as const, url: "https://pbs.twimg.com/media/chart.jpg", poster_url: null, alt: "A chart", duration: null };
    api = { ...api, list: async () => [{ ...first, text: "", media: [picture] }] };
    await open();
    expect(document.querySelector<HTMLImageElement>('[aria-label="Waiting"] img[alt="A chart"]')?.src).toBe(picture.url);
  });

  it("puts new messages below, so that a click stays on the person that the user saw", async () => {
    const [sara, marc] = await api.list();
    let answer: (count: number) => void = () => undefined;
    api = { ...api, list: async () => [sara, marc], check: () => new Promise((resolve) => (answer = resolve)) };
    await open();
    api.list = async () => [{ ...marc, id: "in-9", author_name: "Dana Berg", handle: "dana_demo" }, sara, marc];
    await act(async () => answer(1));
    await settle();
    const names = [...document.querySelectorAll('[aria-label="Waiting"] > li')].map((card) => ["Sara Kim", "Marc Lind", "Dana Berg"].find((name) => card.textContent?.includes(name)));
    expect(names).toEqual(["Sara Kim", "Marc Lind", "Dana Berg"]);
  });

  it("says that it looks while it reads X, and never that nobody waits before it knows", async () => {
    let answer: (count: number) => void = () => undefined;
    api = { ...api, list: async () => [], check: () => new Promise((resolve) => (answer = resolve)) };
    await open();
    expect(document.body.textContent).toContain("Looking for new replies");
    expect(document.body.textContent).not.toContain("Nobody waits for you");
    await act(async () => answer(0));
    await settle();
    expect(document.body.textContent).toContain("Nobody waits for you");
  });

  it("says why it could not look, with one button that looks again", async () => {
    api = { ...api, list: async () => [], check: vi.fn().mockRejectedValueOnce(new Error("Scout uses X now.")).mockResolvedValue(0) };
    await open();
    expect(document.querySelector("[role=alert]")?.textContent).toBe("Scout uses X now.Try again");
    expect(document.body.textContent).not.toContain("Nobody waits for you");
    await press("button", "Try again");
    expect(document.querySelector("[role=alert]")).toBeNull();
    expect(document.body.textContent).toContain("Nobody waits for you");
  });

  it("looks again by itself when the user comes back to the window", async () => {
    api = { ...api, check: vi.fn().mockRejectedValueOnce(new Error("Scout uses X now.")).mockResolvedValue(0) };
    await open();
    await act(async () => window.dispatchEvent(new Event("focus")));
    await settle();
    expect(api.check).toHaveBeenCalledTimes(2);
    expect(document.querySelector("[role=alert]")).toBeNull();
  });

  it("does not open X at each return to the window after a look that worked", async () => {
    const start = Date.now();
    const clock = vi.spyOn(Date, "now").mockReturnValue(start);
    const comeBack = async () => {
      await act(async () => window.dispatchEvent(new Event("focus")));
      await settle();
    };
    api = { ...api, check: vi.fn().mockResolvedValue(0) };
    await open();
    for (let i = 0; i < 4; i++) await comeBack();
    expect(api.check).toHaveBeenCalledTimes(1);
    clock.mockReturnValue(start + 16 * 60_000);
    await comeBack();
    expect(api.check).toHaveBeenCalledTimes(2);
    clock.mockRestore();
  });

  it("says so when nobody waits", async () => {
    api = { ...api, list: async () => [] };
    await open();
    expect(document.body.textContent).toContain("Nobody waits for you");
    find("button", "Open Scout");
  });
});
