import { beforeEach, describe, expect, it, vi } from "vitest";
import { fakeEvents } from "../test/fakeEvents";
import { fakeScout, held, scoutPost } from "../test/fakeScout";
import { clearElementsOnly, clearScreen, find, key, press, settle, show, type } from "../test/screen";
import { p3 } from "./api";
import { forgetAllReplies } from "./replies";
import { ReplyBox } from "./ReplyBox";
import type { DraftView } from "./types";

type Extra = Partial<Parameters<typeof ReplyBox>[0]>;

const onDismiss = vi.fn();
const boxes = (posts: number[], extra: Extra = {}) => (
  <main>
    {posts.map((n) => (
      <section key={n} aria-label={`Post ${n}`}>
        <ReplyBox item={scoutPost(n)} canDraft onDismiss={onDismiss} onChanged={() => undefined} {...extra} />
      </section>
    ))}
  </main>
);
const box = (n: number) => document.querySelector<HTMLElement>(`[aria-label="Post ${n}"]`)!;
const field = (n: number) => box(n).querySelector("textarea")!;
const button = (n: number, name: string) => find("button", name, box(n));
const likeSwitch = (n: number) => box(n).querySelector<HTMLInputElement>('input[role="switch"]');

beforeEach(async () => {
  await clearScreen();
  forgetAllReplies();
  onDismiss.mockReset();
});

describe("text that the user typed", () => {
  it("stays when the draft of the AI arrives later, and can go out before that", async () => {
    const rust = fakeScout([scoutPost(1)]);
    const draft = held<DraftView>();
    rust.generate.mockImplementationOnce(() => draft.promise);
    await show(boxes([1]));
    await type(field(1), "My own words.");
    await settle();
    expect(button(1, "Reply").matches(":enabled")).toBe(true);
    draft.resolve({ ...(await p3.draftGet("d-e1")), edited_text: "Idea 1", initial_text: "Idea 1" });
    await settle();
    expect(field(1).value).toBe("My own words.");
    expect(rust.text(1)).toBe("My own words.");
  });

  it("stops a draft that did not start yet, so that no AI request is made for nothing", async () => {
    const rust = fakeScout([scoutPost(1), scoutPost(2)]);
    const first = held<DraftView>();
    rust.generate.mockImplementationOnce(() => first.promise);
    await show(boxes([1, 2]));
    await type(field(2), "I answer this one.");
    first.resolve(await p3.draftGet("d-e1"));
    await settle();
    expect(rust.generate.mock.calls.map(([id]) => id)).toEqual(["d-e1"]);
    expect(field(2).value).toBe("I answer this one.");
  });

  it("is stored while the user types, and is there after the page was away", async () => {
    const rust = fakeScout([scoutPost(1)]);
    await show(boxes([1]));
    const slow = held<DraftView>();
    rust.save.mockImplementationOnce(() => slow.promise);
    await type(field(1), "First");
    await type(field(1), "First and second");
    await clearElementsOnly();
    slow.resolve(await p3.draftGet("d-e1"));
    await settle();
    expect(rust.text(1)).toBe("First and second");
    await show(boxes([1]));
    expect(field(1).value).toBe("First and second");
  });

  it("is kept and a message shows when it cannot be stored", async () => {
    const rust = fakeScout([scoutPost(1)]);
    await show(boxes([1]));
    rust.save.mockRejectedValueOnce(new Error("The database is locked."));
    await type(field(1), "Keep this");
    await settle();
    expect(box(1).textContent).toContain("Your text is not saved: The database is locked.");
    expect(field(1).value).toBe("Keep this");
    await press("button", "Try again", box(1));
    expect([box(1).querySelector('[role="alert"]'), rust.text(1)]).toEqual([null, "Keep this"]);
  });

  it("shows no message about a text that is saved after the page was away", async () => {
    const rust = fakeScout([scoutPost(1)]);
    await show(boxes([1]));
    rust.save.mockRejectedValueOnce(new Error("The database is locked."));
    await type(field(1), "Keep this");
    await settle();
    await clearElementsOnly();
    await show(boxes([1]));
    expect([box(1).querySelector('[role="alert"]'), rust.text(1), field(1).value]).toEqual([null, "Keep this", "Keep this"]);
  });

  it("comes back with Undo after each new draft, also with Cmd+Z", async () => {
    fakeScout([scoutPost(1)]);
    await show(boxes([1]));
    await type(field(1), "Five minutes of work.");
    await press("button", "Write a new reply", box(1));
    expect(field(1).value).toBe("Idea 2 for @person_1");
    await press("button", "Write a new reply", box(1));
    await press("button", "Undo", box(1));
    expect(field(1).value).toBe("Idea 2 for @person_1");
    await press("button", "Undo", box(1));
    expect(field(1).value).toBe("Five minutes of work.");
    await press("button", "Undo", box(1));
    expect(field(1).value).toBe("Idea 3 for @person_1");
    await key(field(1), { key: "z", metaKey: true });
    expect(field(1).value).toBe("Idea 2 for @person_1");
  });

  it("is deleted by Skip only after a question", async () => {
    fakeScout([scoutPost(1)]);
    await show(boxes([1]));
    await press("button", "Skip this post", box(1));
    expect(onDismiss).toHaveBeenCalledTimes(1);
    await type(field(1), "My own words.");
    await press("button", "Skip this post", box(1));
    expect(onDismiss).toHaveBeenCalledTimes(1);
    await press("button", "Back", find("dialog", "Skip this post?"));
    expect(field(1).value).toBe("My own words.");
    await press("button", "Skip this post", box(1));
    await press("button", "Skip", find("dialog", "Skip this post?"));
    expect(onDismiss).toHaveBeenCalledTimes(2);
  });

  it("is deleted by Skip only after a question, also when it is behind Undo", async () => {
    fakeScout([scoutPost(1)]);
    await show(boxes([1]));
    await press("button", "Write a new reply", box(1));
    await press("button", "Skip this post", box(1));
    expect(onDismiss).toHaveBeenCalledTimes(1);
    await type(field(1), "My own words.");
    await press("button", "Write a new reply", box(1));
    await press("button", "Skip this post", box(1));
    find("dialog", "Skip this post?");
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });
});

describe("a failed reply that the user discarded in the bar", () => {
  const discardFailed = async (rust: ReturnType<typeof fakeScout>, emit: ReturnType<typeof fakeEvents>) => {
    rust.setStatus(1, "failed");
    await emit("publish:update", { draft_id: "d-e1" });
    rust.setStatus(1, "discarded");
    await emit("publish:update", { draft_id: "d-e1" });
  };

  it("leaves an empty field in which a new answer is saved and goes out", async () => {
    const rust = fakeScout([scoutPost(1)]);
    const emit = fakeEvents();
    await show(boxes([1]));
    rust.save.mockRejectedValueOnce(new Error("The database is locked."));
    await type(field(1), "The first answer.");
    await discardFailed(rust, emit);
    expect([field(1).value, box(1).querySelector('[role="alert"]')]).toEqual(["", null]);
    await press("button", "Undo", box(1));
    expect(field(1).value).toBe("The first answer.");
    await type(field(1), "A new answer.");
    await settle();
    expect((await p3.draftOpen("e1")).edited_text).toBe("A new answer.");
    await press("button", "Reply", box(1));
    expect(rust.publish.mock.calls.map(([id, text]) => [id, text])).toEqual([["d-e1-again", "A new answer."]]);
    expect(box(1).textContent).toContain("Posted");
  });

  it("does not put the discarded text into the new draft when the user comes back", async () => {
    const rust = fakeScout([scoutPost(1)]);
    const emit = fakeEvents();
    await show(boxes([1]));
    await type(field(1), "The first answer.");
    await clearElementsOnly();
    await discardFailed(rust, emit);
    await show(boxes([1]));
    expect(field(1).value).toBe("Idea 1 for @person_1");
    await press("button", "Undo", box(1));
    expect(field(1).value).toBe("The first answer.");
  });

  it("does not take a draft of the AI that arrives after the discard", async () => {
    const rust = fakeScout([scoutPost(1)]);
    const emit = fakeEvents();
    await show(boxes([1]));
    const late = held<DraftView>();
    rust.generate.mockImplementationOnce(() => late.promise);
    await press("button", "Write a new reply", box(1));
    await discardFailed(rust, emit);
    late.resolve({ ...(await p3.draftGet("d-e1")), edited_text: "Too late", initial_text: "Too late" });
    await settle();
    expect(field(1).value).toBe("");
    await type(field(1), "A new answer.");
    await settle();
    expect(box(1).querySelector('[role="alert"]')).toBeNull();
  });
});

it("says why a draft did not open, and forgets it when the draft opens later", async () => {
  fakeScout([scoutPost(1)]);
  vi.spyOn(p3, "draftOpen").mockRejectedValueOnce(new Error("The database is locked."));
  await show(boxes([1]));
  expect(box(1).textContent).toContain("The database is locked.");
  await clearElementsOnly();
  await show(boxes([1]));
  expect(box(1).textContent).not.toContain("The database is locked.");
  expect(field(1).value).toBe("Idea 1 for @person_1");
});

describe("a reply that waits for a different reply", () => {
  it("still shows Sending after the page was away, and goes out one time with the text that the user saw", async () => {
    const rust = fakeScout([scoutPost(1), scoutPost(2)]);
    const first = held();
    rust.publish.mockImplementationOnce(() => first.promise);
    await show(boxes([1, 2]));
    await press("button", "Reply", box(1));
    await type(field(2), "Old text");
    await press("button", "Reply", box(2));
    await clearElementsOnly();
    await show(boxes([1, 2]));
    expect(button(2, "Sending").matches(":disabled")).toBe(true);
    expect([field(2).value, field(2).disabled]).toEqual(["Old text", true]);
    expect(button(2, "Skip this post").matches(":disabled")).toBe(true);
    first.resolve();
    await settle();
    expect(rust.publish.mock.calls.map(([, text]) => text)).toEqual(["Idea 1 for @person_1", "Old text"]);
    expect(box(2).textContent).toContain("Posted");
  });

  it("shows why it did not go out after the page was away", async () => {
    const rust = fakeScout([scoutPost(1)]);
    const answer = held();
    rust.publish.mockImplementationOnce(() => answer.promise);
    await show(boxes([1]));
    await press("button", "Reply", box(1));
    await clearElementsOnly();
    answer.reject(new Error('Contains a banned phrase: "game changing".'));
    await settle();
    await show(boxes([1]));
    expect(box(1).textContent?.split("banned phrase")).toHaveLength(2);
    expect(button(1, "Reply").matches(":enabled")).toBe(true);
  });
});

describe("Like the post too", () => {
  const likes = (rust: ReturnType<typeof fakeScout>) => rust.publish.mock.calls.map(([, , mode, alsoLike]) => [mode, alsoLike]);

  it("is a visible switch that is on at the first start", async () => {
    const rust = fakeScout([scoutPost(1)]);
    await show(boxes([1]));
    expect(box(1).textContent).toContain("Like the post too");
    expect(likeSwitch(1)?.checked).toBe(true);
    await press("button", "Reply", box(1));
    expect(likes(rust)).toEqual([["reply", true]]);
  });

  it("likes nothing when it is off, and keeps the last choice", async () => {
    const rust = fakeScout([scoutPost(1), scoutPost(2)]);
    await show(boxes([1, 2]));
    likeSwitch(1)?.click();
    await settle();
    expect(likeSwitch(2)?.checked).toBe(false);
    await clearElementsOnly();
    await show(boxes([1, 2]));
    expect(likeSwitch(1)?.checked).toBe(false);
    await press("button", "Reply", box(1));
    expect(likes(rust)).toEqual([["reply", false]]);
  });

  it("is not there for a quote or for the own post, and then nothing is liked", async () => {
    const rust = fakeScout([scoutPost(1), scoutPost(2)]);
    await p3.draftOpen("e1");
    await p3.draftSetMode("d-e1", "quote");
    await show(boxes([1]));
    expect(likeSwitch(1)).toBeNull();
    await press("button", "Quote", box(1));
    await clearElementsOnly();
    await show(boxes([2], { isOwnPost: true }));
    expect(likeSwitch(2)).toBeNull();
    await press("button", "Reply", box(2));
    expect(likes(rust)).toEqual([["quote", false], ["reply", false]]);
  });
});
