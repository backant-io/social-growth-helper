import { beforeEach, describe, expect, it, vi } from "vitest";
import * as creatorApiModule from "../../lib/creatorApi";
import { createMockCreator } from "../../lib/creatorMock";
import type { WriteTab } from "../../lib/place";
import type { OgcDraft } from "../../lib/types";
import { clearElementsOnly, clearScreen, find, press, settle, show, type } from "../../test/screen";
import { compose, resetCompose } from "./compose";
import { WritePage } from "./WritePage";

type Send = NonNullable<Parameters<typeof createMockCreator>[0]>;

let api: ReturnType<typeof createMockCreator>;
let send: Send;
const posted: Send = ({ id }) => ({ status: "published", published_url: `https://x.com/you/status/${id}`, published_at: "2026-12-20T12:00:00Z" });
const text = () => document.body.textContent ?? "";
const area = (name = "Post text") => find("textbox", name) as HTMLTextAreaElement;
const go = async (tab: WriteTab) => {
  await clearElementsOnly();
  await show(<WritePage tab={tab} go={() => undefined} />);
};
const confirmPost = async (button = "Post") => {
  await press("button", button);
  await press("button", "Post", find("dialog", /^Post th/));
};
const queued = async () => (await api.queueList()).map(({ draft }) => draft.edited_text);
const saved = async () => (await api.savesList()).map(({ draft }) => draft.edited_text);
const useHook = async () => {
  await press("button", "Hook ideas");
  await press("button", "Use version 1");
};

beforeEach(async () => {
  await clearScreen();
  resetCompose();
  send = posted;
  api = createMockCreator((draft) => send(draft));
  vi.spyOn(creatorApiModule, "creatorApi").mockImplementation(() => api);
  await show(<WritePage tab="write" go={() => undefined} />);
});

describe("a version of the AI that the user took", () => {
  it.each([
    ["Queue", queued],
    ["Save", saved],
  ])("stays after %s when the list of versions closes or changes", async (button, list) => {
    await useHook();
    await type(area(), "my own edit of version 1");
    await press("button", button);
    await press("button", "3 more");
    expect(await list()).toEqual(["my own edit of version 1"]);
    await press("button", "Close");
    expect(await list()).toEqual(["my own edit of version 1"]);
  });

  it("goes out of the list of versions after it left the field, so nobody can send it two times", async () => {
    await useHook();
    await press("button", "Queue");
    expect(find("region", "Hook ideas").querySelectorAll("li")).toHaveLength(2);
    await press("button", "Use version 1");
    expect(await queued()).not.toContain(area().value);
  });

  it("does not stop the next versions after it is on X", async () => {
    await useHook();
    await confirmPost();
    expect(text()).toContain("Posted.");
    await press("button", "Use Contrarian take with a reason");
    expect(document.querySelector("[role=alert]")).toBeNull();
    expect(find("region", "Contrarian take with a reason").querySelectorAll("li")).toHaveLength(3);
  });

  it("is deleted when the user did not take it", async () => {
    await press("button", "Hook ideas");
    expect(await api.drafts()).toHaveLength(3);
    await press("button", "Close");
    expect(await api.drafts()).toEqual([]);
  });
});

describe("the text of the user", () => {
  const usesInList = () => [...document.querySelectorAll("section li")].filter((row) => row.textContent?.includes("Your text")).map((row) => row.querySelectorAll("p")[1].textContent);

  it("stays in the list while the user asks for more versions, also when the AI does not answer", async () => {
    await type(area(), "my own long text");
    await press("button", "Improve my text");
    await press("button", "Use version 1");
    const works = api.assist;
    api.assist = () => Promise.reject(new Error("the AI is not there"));
    await press("button", "3 more");
    expect(usesInList()).toEqual(["my own long text"]);
    api.assist = works;
    await press("button", "Try again");
    await press("button", "Use", find("region", "Better versions"));
    expect(area().value).toBe("my own long text");
  });

  it("stays next to the edited version when the user takes a different version", async () => {
    await type(area(), "my own long text");
    await press("button", "Improve my text");
    await press("button", "Use version 1");
    await type(area(), "version 1 with my edit");
    await press("button", "Use version 2");
    expect(usesInList()).toEqual(["my own long text", "version 1 with my edit"]);
    await press("button", "Close");
    expect((await api.drafts()).map(({ edited_text }) => edited_text)).toEqual(["Clearer: my own long text", area().value]);
  });

  it("stays in the list when the user continues a different draft", async () => {
    const other = await api.createBlank(null, "an other draft");
    await api.draftSave(other.id, null, "");
    await type(area(), "my own long text");
    await press("button", "Improve my text");
    await press("button", "Use version 1");
    await go("drafts");
    await press("button", "Continue");
    await go("write");
    expect(area().value).toBe("an other draft");
    expect(usesInList()).toEqual(["my own long text"]);
  });

  it("does not come back as old text when the queue opens a post that is in the field", async () => {
    await type(area(), "first words");
    await press("button", "Queue");
    await go("queue");
    await press("button", "Edit");
    await go("write");
    await type(area(), "better words");
    await go("queue");
    await press("button", "Edit");
    await go("write");
    expect(area().value).toBe("better words");
  });
});

describe("Clear", () => {
  it.each([
    ["queue", queued],
    ["drafts", saved],
  ] as const)("empties the field and keeps the post in the %s", async (tab, list) => {
    const draft = await api.createBlank(null, "for the first of January");
    await (tab === "queue" ? api.queueAdd(draft.id, "2027-01-01T09:00:00Z") : api.draftSave(draft.id, null, ""));
    await go(tab);
    await press("button", tab === "queue" ? "Edit" : "Continue");
    await go("write");
    expect(area().value).toBe("for the first of January");
    await press("button", "Clear");
    expect(area().value).toBe("");
    expect(await list()).toEqual(["for the first of January"]);
  });

  it("deletes a text that is in no list", async () => {
    await type(area(), "x");
    await press("button", "Post");
    await press("button", "Back", find("dialog", /^Post this/));
    await press("button", "Clear");
    expect(await api.drafts()).toEqual([]);
  });
});

describe("Delete in Drafts", () => {
  it("keeps the same post in the queue", async () => {
    const draft = await api.createBlank(null, "in both lists");
    await api.queueAdd(draft.id, "2027-01-01T09:00:00Z");
    await api.draftSave(draft.id, null, "");
    await go("drafts");
    await press("button", "Delete");
    expect([await saved(), await queued()]).toEqual([[], ["in both lists"]]);
  });
});

describe("a thread with part 1 on X and part 2 not", () => {
  const onX: string[] = [];

  beforeEach(async () => {
    onX.length = 0;
    send = (draft) => {
      if (draft.edited_text === "two") return { status: "failed", error_message: "X was slow" };
      onX.push(draft.edited_text);
      return posted(draft);
    };
    await type(area(), "one");
    await press("button", "Add part");
    await type(area("Part 2"), "two");
    await press("button", "Add part");
    await type(area("Part 3"), "three");
    await confirmPost();
    expect(onX).toEqual(["one"]);
    send = (draft) => {
      onX.push(draft.edited_text);
      return posted(draft);
    };
  });

  const partsOnX = async () => (await api.drafts()).filter(({ status }) => status === "published").map(({ id }) => id);

  it("sends the complete thread from the queue, so that part 2 answers part 1", async () => {
    const publishThread = vi.spyOn(api, "publishThread");
    const [first] = await partsOnX();
    await go("queue");
    expect(text()).toContain("Thread, 3 parts");
    expect(text()).toContain("1 on X");
    expect(text()).toContain("Didn't post: X was slow");
    await press("button", "Post");
    expect(find("dialog", "Post these 2 parts to X?").textContent).not.toContain("one");
    await press("button", "Post", find("dialog", "Post these 2 parts to X?"));
    expect(publishThread.mock.calls[0][0]).toHaveLength(3);
    expect(publishThread.mock.calls[0][0][0]).toBe(first);
    expect(onX).toEqual(["one", "two", "three"]);
    expect(text()).toContain("Posted.");
  });

  it.each(["Queue", "Save"])("stays complete in the queue after %s, with its time", async (button) => {
    const [first] = await partsOnX();
    for (const { id } of await api.queueList()) await api.queueReschedule(id, "2027-01-01T09:00:00Z");
    await press("button", button);
    expect(document.querySelector("[role=alert]")).toBeNull();
    expect(text()).toContain("In the queue.");
    const items = await api.queueList();
    expect(items.map(({ draft }) => draft.edited_text)).toEqual(["two", "three"]);
    expect(items.map(({ scheduled_for }) => scheduled_for)).toEqual(["2027-01-01T09:00:00Z", "2027-01-01T09:00:00Z"]);
    expect(items[0].earlier_parts.map(({ id }) => id)).toEqual([first]);
  });

  it("does not stop the user from an other draft, and comes back complete", async () => {
    const other = await api.createBlank(null, "an other draft");
    await api.draftSave(other.id, null, "");
    await type(area("Part 3"), "three, with an edit");
    await go("drafts");
    await press("button", "Continue");
    await go("write");
    expect(area().value).toBe("an other draft");
    await go("queue");
    await press("button", "Edit");
    await go("write");
    expect(text()).toContain("Posted · View on X");
    expect([area("Part 2").value, area("Part 3").value]).toEqual(["two", "three, with an edit"]);
    await confirmPost("Post the rest");
    expect(onX).toEqual(["one", "two", "three, with an edit"]);
  });

  it("stays in the queue after Clear", async () => {
    await press("button", "Clear");
    expect(area().value).toBe("");
    expect(await queued()).toEqual(["two", "three"]);
  });

  it("cannot move to the drafts, because only the queue knows the part on X", async () => {
    await go("queue");
    expect(() => find("button", "Move to drafts")).toThrow("No button");
  });
});

describe("while a post goes out", () => {
  it.each([
    ["shows why it failed", { status: "failed", error_message: "X was slow" }, "Didn't post: X was slow"],
    ["shows that it is on X", { status: "published", published_url: "https://x.com/you/status/1" }, "Posted."],
  ] as const)("the text cannot change, and Write %s", async (_, result, words) => {
    let answer: (value: Pick<OgcDraft, "status">) => void = () => undefined;
    send = () => new Promise((resolve) => (answer = resolve));
    await useHook();
    const sent = area().value;
    await confirmPost();
    expect(text()).toContain("Posting…");
    expect(find("button", "Use version 2").matches(":disabled")).toBe(true);
    const [, second] = (await api.drafts()).filter(({ status }) => status === "variant");
    compose().pick(second);
    await expect(compose().open([second])).rejects.toThrow("Wait");
    expect(area().value).toBe(sent);
    answer(result);
    await settle();
    expect(text()).toContain(words);
  });
});

describe("a queued post with a result that is not known", () => {
  const unknown = (draft: OgcDraft) => ({ draft_id: draft.id, what: "your own post", look_url: "https://x.com/me", text_known: false, can_deny: false });

  it("asks the user after the post left the queue", async () => {
    send = (draft) => ({ status: "unconfirmed", unknown_result: unknown(draft) });
    const draft = await api.createBlank(null, "my own post");
    await api.queueAdd(draft.id, null);
    await go("queue");
    await confirmPost();
    expect(await queued()).toEqual([]);
    for (const part of ["The text can be different from the text on X.", "Is it on X?", "Look on X", "It is on X"]) expect(text()).toContain(part);
    expect(text()).not.toContain("post again");
  });

  it("asks in the row of a thread and does not send the rest before the answer", async () => {
    send = (draft) => (draft.edited_text === "one" ? { status: "unconfirmed", unknown_result: unknown(draft) } : posted(draft));
    const parts = [await api.createBlank(null, "one"), await api.createBlank(null, "two")];
    await api.queueAddThread(parts.map(({ id }) => id));
    await go("queue");
    await confirmPost();
    expect(await queued()).toEqual(["two"]);
    expect(text()).toContain("Is it on X?");
    expect(find("button", "Post").matches(":disabled")).toBe(true);
  });
});
