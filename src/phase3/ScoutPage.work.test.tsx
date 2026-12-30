import { act } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fakeEvents } from "../test/fakeEvents";
import { fakeScout, held, scoutPost } from "../test/fakeScout";
import { clearElementsOnly, clearScreen, find, key, press, settle, show, type } from "../test/screen";
import { p3 } from "./api";
import { forgetAllReplies } from "./replies";
import { ScoutPage } from "./ScoutPage";
import type { DraftView } from "./types";

let emit: ReturnType<typeof fakeEvents>;
const open = () => show(<ScoutPage startOpen={false} go={() => undefined} />);
const cards = () => [...document.querySelectorAll("article")];
const names = () => cards().map((card) => card.querySelector(".font-bold")?.textContent);
const chosen = () => document.querySelector('article[aria-current="true"] .font-bold')?.textContent;
const card = (n: number) => cards().find((element) => element.querySelector(".font-bold")?.textContent === `Person ${n}`)!;
const repostMenu = async (n: number, choice: string) => {
  await press("button", "Repost options", card(n)).catch(() => press("button", "Reposted. Repost options", card(n)));
  const entry = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find((item) => item.textContent === choice);
  if (!entry) throw new Error(`No ${choice} in ${document.querySelector('[role="menu"]')?.textContent}`);
  await act(async () => entry.click());
  await settle();
};
const progress = { session_id: "s1", scanned: 12, queued: 1, scored: 5, elapsed_sec: 30, target: 20 };

beforeEach(async () => {
  await clearScreen();
  forgetAllReplies();
  Element.prototype.scrollIntoView = () => undefined;
  emit = fakeEvents();
});

describe("the list while the user works in it", () => {
  it("puts a new post below the others and keeps the chosen post, also when its score is higher", async () => {
    const rust = fakeScout([scoutPost(2), scoutPost(3), scoutPost(4)]);
    await open();
    await key(document.body, { key: "j" });
    expect(chosen()).toBe("Person 3");
    rust.add(scoutPost(1, 99));
    await emit("scout:progress", progress);
    expect(names()).toEqual(["Person 2", "Person 3", "Person 4", "Person 1"]);
    expect(chosen()).toBe("Person 3");
    await key(document.body, { key: "d" });
    expect(rust.dismiss.mock.calls.map(([id]) => id)).toEqual(["e3"]);
    await clearElementsOnly();
    await open();
    expect(names()).toEqual(["Person 1", "Person 2", "Person 4"]);
  });

  it("chooses the post before the last one after the last one is skipped", async () => {
    fakeScout([scoutPost(1), scoutPost(2), scoutPost(3)]);
    await open();
    await key(document.body, { key: "j" });
    await key(document.body, { key: "j" });
    await key(document.body, { key: "d" });
    expect(chosen()).toBe("Person 2");
    await key(document.body, { key: "Enter" });
    expect(document.activeElement).toBe(card(2).querySelector("textarea"));
  });

  it("does not skip a post while its reply waits or goes out, and asks before it deletes own text", async () => {
    const rust = fakeScout([scoutPost(1), scoutPost(2)]);
    const first = held();
    rust.publish.mockImplementationOnce(() => first.promise);
    await open();
    await press("button", "Reply", card(1));
    await key(document.body, { key: "d" });
    expect(find("button", "Skip this post", card(1)).matches(":disabled")).toBe(true);
    await type(card(2).querySelector("textarea")!, "My own words.");
    await key(document.body, { key: "j" });
    await key(document.body, { key: "d" });
    find("dialog", "Skip this post?");
    expect(rust.dismiss).not.toHaveBeenCalled();
    first.resolve();
    await settle();
  });

  it("asks before it skips a post with a text that the app did not read yet", async () => {
    const rust = fakeScout([{ ...scoutPost(1), draft_text: "My reply from yesterday." }, scoutPost(2)]);
    const slow = held<DraftView>();
    vi.spyOn(p3, "draftOpen").mockImplementation(() => slow.promise);
    await open();
    expect(card(1).querySelector("textarea")?.value).toBe("My reply from yesterday.");
    await key(document.body, { key: "d" });
    await press("button", "Back", find("dialog", "Skip this post?"));
    expect(rust.dismiss).not.toHaveBeenCalled();
    await key(document.body, { key: "j" });
    await key(document.body, { key: "d" });
    expect(rust.dismiss.mock.calls.map(([id]) => id)).toEqual(["e2"]);
  });

  it("uses the keys on the post in which the user works, not on the first one", async () => {
    const rust = fakeScout([scoutPost(1), scoutPost(2), scoutPost(3), scoutPost(4)]);
    await open();
    await press("button", "Write a new reply", card(3));
    expect(chosen()).toBe("Person 3");
    await act(async () => card(2).querySelector("textarea")!.focus());
    expect(chosen()).toBe("Person 2");
    await key(document.body, { key: "d" });
    expect(rust.dismiss.mock.calls.map(([id]) => id)).toEqual(["e2"]);
  });

  it("does not skip a post that is not on the screen, and chooses the first one that is", async () => {
    const rust = fakeScout([scoutPost(1), scoutPost(2), scoutPost(3), scoutPost(4)]);
    await open();
    const height = window.innerHeight / 2;
    const scrolledPast = 2;
    const places = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      return new DOMRect(0, (Number(this.id.replace("scout-card-", "")) - scrolledPast) * height, 600, height);
    });
    await key(document.body, { key: "?" });
    expect(chosen()).toBe("Person 1");
    await key(document.body, { key: "d" });
    expect(rust.dismiss).not.toHaveBeenCalled();
    expect(chosen()).toBe("Person 3");
    await key(document.body, { key: "d" });
    expect(rust.dismiss.mock.calls.map(([id]) => id)).toEqual(["e3"]);
    places.mockRestore();
  });

  it("skips one post when the user holds D", async () => {
    const rust = fakeScout([scoutPost(1), scoutPost(2), scoutPost(3)]);
    await open();
    await key(document.body, { key: "d" });
    await key(document.body, { key: "d", repeat: true });
    expect(rust.dismiss).toHaveBeenCalledTimes(1);
  });
});

describe("a problem with one post", () => {
  it("shows at that post with the reason when X refuses the repost, and Try again works", async () => {
    const rust = fakeScout([scoutPost(1), scoutPost(2)]);
    rust.engage.mockResolvedValueOnce({ ok: false, message: "repost failed: X shows a rate limit.", published_post_id: null });
    await open();
    await repostMenu(2, "Repost");
    expect(card(2).textContent).toContain("Didn't repost: X shows a rate limit.");
    expect(document.body.textContent?.split("Didn't repost")).toHaveLength(2);
    await press("button", "Try again", card(2));
    expect(card(2).textContent).not.toContain("Didn't repost");
    await clearElementsOnly();
    await open();
    await repostMenu(2, "Undo repost");
    expect(rust.engage.mock.calls.map(([id, , undo]) => [id, undo])).toEqual([["o2", false], ["o2", false], ["o2", true]]);
  });

  it("shows at that post when the change to a quote fails, and keeps the text", async () => {
    const rust = fakeScout([scoutPost(1), scoutPost(2)]);
    await open();
    await type(card(2).querySelector("textarea")!, "My own words.");
    rust.setMode.mockRejectedValueOnce(new Error("The database is locked."));
    await repostMenu(2, "Quote");
    expect(card(2).textContent).toContain("Didn't change to a quote: The database is locked.");
    await press("button", "Try again", card(2));
    find("button", "Quote", card(2));
    expect(card(2).querySelector("textarea")?.value).toBe("My own words.");
  });

  it("shows at that post when Skip fails", async () => {
    const rust = fakeScout([scoutPost(1), scoutPost(2)]);
    rust.dismiss.mockRejectedValueOnce(new Error("The database is locked."));
    await open();
    await press("button", "Skip this post", card(1));
    expect(card(1).textContent).toContain("Not skipped: The database is locked.");
    await press("button", "Try again", card(1));
    expect(names()).toEqual(["Person 2"]);
  });
});

it("reads the list again after a failure, with one message and one button", async () => {
  fakeScout([scoutPost(1)]);
  vi.spyOn(p3, "scoutStatus").mockRejectedValueOnce(new Error("The database is locked."));
  await open();
  expect(document.body.textContent?.split("The app could not read the posts of Scout.")).toHaveLength(2);
  expect(document.body.textContent).not.toContain("The database is locked.");
  expect(document.querySelector('[aria-label^="Loading"]')).toBeNull();
  await press("button", "Try again");
  expect(names()).toEqual(["Person 1"]);
  expect(document.body.textContent).not.toContain("The app could not read");
});
