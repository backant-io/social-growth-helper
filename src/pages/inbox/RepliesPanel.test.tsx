import { beforeEach, describe, expect, it, vi } from "vitest";
import * as inboxApiModule from "../../lib/inboxApi";
import { createMockInbox } from "../../lib/inboxApi";
import { p3 } from "../../phase3/api";
import type { ModelProblem } from "../../phase3/types";
import { clearScreen, find, press, show } from "../../test/screen";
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
    expect(document.querySelector('[aria-label="Waiting"]')?.textContent).not.toContain("Sara Kim");
    expect((await api.list()).find((item) => item.id === "in-1")?.status).toBe("dismissed");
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

  it("says so when nobody waits", async () => {
    api = { ...api, list: async () => [] };
    await open();
    expect(document.body.textContent).toContain("Nobody waits for you");
    find("button", "Open Scout");
  });
});
