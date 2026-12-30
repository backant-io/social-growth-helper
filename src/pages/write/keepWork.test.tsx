import { beforeEach, describe, expect, it, vi } from "vitest";
import * as creatorApiModule from "../../lib/creatorApi";
import * as picker from "../../lib/pickComposeMedia";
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
const attach = async (...names: string[]) => {
  vi.spyOn(picker, "pickComposeMediaFiles").mockResolvedValue(names.map((name) => `/tmp/${name}`));
  await press("button", "Media");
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

it("keeps the topic and adds the wish of the user for the next versions, also with Try again", async () => {
  await type(find("textbox", "Topic") as HTMLInputElement, "our agent office");
  await press("button", "Use Contrarian take with a reason");
  const generate = vi.spyOn(api, "generate").mockRejectedValueOnce(new Error("the AI is not there"));
  await type(find("textbox", "What should change?") as HTMLInputElement, "shorter");
  await press("button", "3 more");
  await press("button", "Try again");
  expect(generate.mock.calls.map(([, topic, wish]) => [topic, wish])).toEqual([["our agent office", "shorter"], ["our agent office", "shorter"]]);
  expect((find("textbox", "What should change?") as HTMLInputElement).value).toBe("shorter");
});

it("writes about the topic that the user gives, from a template and from a picked post", async () => {
  const [generate, variation] = [vi.spyOn(api, "generate"), vi.spyOn(api, "variation")];
  await type(find("textbox", "Topic") as HTMLInputElement, "our local dashboard");
  await press("button", "Use Contrarian take with a reason");
  await press("button", /^Use the post of/);
  expect(generate.mock.calls[0][1]).toBe("our local dashboard");
  expect(variation.mock.calls[0][1]).toBe("our local dashboard");
});

it("shows only the last own text next to 3 new versions, so the list does not grow", async () => {
  await press("button", "Use Contrarian take with a reason");
  for (const edit of ["first edit", "second edit", "third edit"]) {
    await press("button", "Use version 1");
    await type(area(), edit);
    await press("button", "3 more");
  }
  const rows = () => [...document.querySelectorAll("section[aria-label='Contrarian take with a reason'] li")];
  expect(rows()).toHaveLength(4);
  expect(rows()[0].textContent).toContain("third edit");
  await press("button", "Remove all");
  expect(rows()).toHaveLength(0);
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
    await press("button", "Remove all");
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
    expect(api.allDrafts()).toHaveLength(3);
    await press("button", "Remove all");
    expect(api.allDrafts()).toEqual([]);
    expect(text()).not.toContain("Undo");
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
    await press("button", "Remove all");
    expect(usesInList()).toEqual([]);
    await press("button", "Undo");
    expect(usesInList()).toEqual(["my own long text", "version 1 with my edit"]);
    await press("button", "Remove all");
    const version2 = area().value;
    await press("button", "Save");
    expect(api.allDrafts().map(({ edited_text }) => edited_text)).toEqual([version2]);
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

  it("gives the text and its image back with Undo, and deletes them only when the user went on", async () => {
    await type(area(), "a text that took an hour");
    await attach("chart.png");
    await press("button", "Post");
    await press("button", "Back", find("dialog", /^Post this/));
    await press("button", "Clear");
    expect(area().value).toBe("");
    await press("button", "Undo");
    expect(area().value).toBe("a text that took an hour");
    expect(text()).toContain("Image · chart.png");
    expect(text()).not.toContain("Undo");
    await press("button", "Clear");
    await type(area(), "a different text");
    await press("button", "Save");
    expect(api.allDrafts().map(({ edited_text }) => edited_text)).toEqual(["a different text"]);
  });

  it("loses no text when the user writes before Undo", async () => {
    await type(area(), "the old text");
    await press("button", "Clear");
    await type(area(), "the new text");
    await press("button", "Undo");
    expect([area("Part 1").value, area("Part 2").value]).toEqual(["the old text", "the new text"]);
  });
});

describe("Delete in Drafts", () => {
  it("asks first", async () => {
    const draft = await api.createBlank(null, "one hour of work");
    await api.draftSave(draft.id, null, "");
    await go("drafts");
    await press("button", "Delete");
    await press("button", "Back", find("dialog", "Delete this draft?"));
    expect(await saved()).toEqual(["one hour of work"]);
    await press("button", "Delete");
    await press("button", "Delete", find("dialog", "Delete this draft?"));
    expect([await saved(), api.allDrafts()]).toEqual([[], []]);
  });

  it("does not take the same text out of the field, and Save still works there", async () => {
    await type(area(), "in the field and in Drafts");
    await press("button", "Save");
    await go("drafts");
    await press("button", "Continue");
    await press("button", "Delete");
    await press("button", "Delete", find("dialog", "Delete this draft?"));
    await go("write");
    expect(area().value).toBe("in the field and in Drafts");
    await press("button", "Save");
    expect(await saved()).toEqual(["in the field and in Drafts"]);
  });
});

describe("one place for each post", () => {
  it("is in the queue after Queue, and in Drafts after Save", async () => {
    await type(area(), "one post");
    await press("button", "Save");
    await go("drafts");
    await press("button", "Continue");
    await go("write");
    await press("button", "Queue");
    expect([await saved(), await queued()]).toEqual([[], ["one post"]]);
    await go("queue");
    await press("button", "Edit");
    await go("write");
    await press("button", "Save");
    expect([await saved(), await queued()]).toEqual([["one post"], []]);
  });
});

describe("a post of the queue that changes in Write", () => {
  const thread = async () => {
    const parts = [];
    for (const words of ["one", "two", "three"]) parts.push((await api.createBlank(null, words)).id);
    await api.setMedia(parts[0], ["/tmp/chart.png"]);
    await api.queueAddThread(parts);
    await go("queue");
    await press("button", "Edit");
    await go("write");
    await type(area("Part 1"), "one, with an edit");
    await press("button", "Remove Image · chart.png");
    await press("button", "Remove part 2");
  };

  it("stays as it was in the queue after Clear", async () => {
    await thread();
    await press("button", "Clear");
    expect(await queued()).toEqual(["one", "two", "three"]);
    expect((await api.queueList())[0].draft.media_paths).toEqual(["/tmp/chart.png"]);
  });

  it.each(["Queue", "Save"])("gets all changes with %s, and the removed part is gone", async (button) => {
    await thread();
    await press("button", button);
    expect(document.querySelector("[role=alert]")).toBeNull();
    const items = button === "Queue" ? await api.queueList() : await api.savesList();
    expect(items.map(({ draft }) => draft.edited_text).sort()).toEqual(["one, with an edit", "three"]);
    expect(items.flatMap(({ draft }) => draft.media_paths)).toEqual([]);
    expect(api.allDrafts()).toHaveLength(2);
  });

  it("goes out without the removed part, and the queue is empty then", async () => {
    await thread();
    await confirmPost();
    expect(text()).toContain("Posted 2 parts.");
    expect(await queued()).toEqual([]);
  });

  it("gets a removed part back with Undo, next to an edit that came later", async () => {
    await thread();
    await type(area("Part 1"), "one, with a second edit");
    await press("button", "Undo");
    expect([area("Part 1"), area("Part 2"), area("Part 3")].map(({ value }) => value)).toEqual(["one, with a second edit", "two", "three"]);
  });

  it("keeps the new text when the old one goes out from the queue, and the queue says it before", async () => {
    await type(area(), "old text");
    await press("button", "Queue");
    await go("queue");
    await press("button", "Edit");
    await go("write");
    await type(area(), "a much better second text");
    await go("queue");
    expect(text()).toContain("You changed this text in Write.");
    await confirmPost();
    await go("write");
    expect(area().value).toBe("a much better second text");
    await press("button", "Save");
    expect(await saved()).toEqual(["a much better second text"]);
  });
});

describe("an old draft", () => {
  it("keeps its image and its place in Drafts after a restart, also behind many newer ones", async () => {
    const old = await api.createBlank(null, "an old text");
    await api.setMedia(old.id, ["/tmp/chart.png"]);
    await api.draftSave(old.id, null, "");
    for (let count = 0; count < 70; count++) await api.createBlank(null, `newer ${count}`);
    await go("drafts");
    await press("button", "Continue");
    resetCompose();
    await go("write");
    expect(text()).toContain("Image · chart.png");
    await type(area(), "an old text, now better");
    await press("button", "Save");
    expect((await api.savesList()).map(({ draft }) => [draft.id, draft.edited_text, draft.media_paths])).toEqual([[old.id, "an old text, now better", ["/tmp/chart.png"]]]);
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

  const partsOnX = async () => api.allDrafts().filter(({ status }) => status === "published").map(({ id }) => id);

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
    const [, second] = api.allDrafts().filter(({ status }) => status === "variant");
    compose().pick(second);
    await expect(compose().open([second])).rejects.toThrow("Wait");
    expect(area().value).toBe(sent);
    answer(result);
    await settle();
    expect(text()).toContain(words);
  });

  it("does not send the rest of a thread while a part goes out", async () => {
    send = (draft) => (draft.edited_text === "one" ? { status: "publishing" } : posted(draft));
    const parts = [await api.createBlank(null, "one"), await api.createBlank(null, "two")];
    await api.queueAddThread(parts.map(({ id }) => id));
    await go("queue");
    await confirmPost();
    expect(await queued()).toEqual(["two"]);
    expect(text()).toContain("Checking…");
    expect(find("button", "Post").matches(":disabled")).toBe(true);
  });
});
