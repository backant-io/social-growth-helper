import { beforeEach, describe, expect, it, vi } from "vitest";
import * as inboxApiModule from "../../lib/inboxApi";
import { createMockInbox } from "../../lib/inboxApi";
import { held } from "../../test/fakeScout";
import { clearScreen, find, press, settle, show } from "../../test/screen";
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
