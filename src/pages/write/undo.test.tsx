import { beforeEach, describe, expect, it, vi } from "vitest";
import * as creatorApiModule from "../../lib/creatorApi";
import { createMockCreator } from "../../lib/creatorMock";
import type { WriteTab } from "../../lib/place";
import type { OgcDraft } from "../../lib/types";
import { clearElementsOnly, clearScreen, find, focus, press, show, type } from "../../test/screen";
import { resetCompose } from "./compose";
import { WritePage } from "./WritePage";

type Send = NonNullable<Parameters<typeof createMockCreator>[0]>;

let api: ReturnType<typeof createMockCreator>;
let send: Send;
const posted: Send = ({ id }) => ({ status: "published", published_url: `https://x.com/you/status/${id}`, published_at: "2026-12-20T12:00:00Z" });
const text = () => document.body.textContent ?? "";
const parts = () => [...document.querySelectorAll("textarea")].map(({ value }) => value);
const area = (name = "Post text") => find("textbox", name);
const canUndo = () => [...document.querySelectorAll("button")].some((button) => button.textContent === "Undo");
const saved = async () => (await api.savesList()).map(({ draft }) => draft.edited_text).sort();
const go = async (tab: WriteTab) => {
  await clearElementsOnly();
  await show(<WritePage tab={tab} go={() => undefined} />);
};
const restart = async () => {
  resetCompose();
  await go("write");
};
const writeThread = async (...texts: string[]) => {
  await type(area(), texts[0]);
  for (const [index, words] of texts.slice(1).entries()) {
    await press("button", "Add part");
    await type(area(`Part ${index + 2}`), words);
  }
};
const continueSaved = async (words: string) => {
  await go("drafts");
  const row = [...document.querySelectorAll("li")].find((item) => item.textContent?.includes(words));
  await press("button", "Continue", row);
  await go("write");
};
const confirmPost = async () => {
  await press("button", "Post");
  await press("button", "Post", find("dialog", /^Post th/));
};

beforeEach(async () => {
  await clearScreen();
  resetCompose();
  send = posted;
  api = createMockCreator((draft) => send(draft));
  vi.spyOn(creatorApiModule, "creatorApi").mockImplementation(() => api);
  await show(<WritePage tab="write" go={() => undefined} />);
});

describe("Undo of a removed part", () => {
  beforeEach(async () => {
    await writeThread("one", "two", "three");
    await press("button", "Save");
    await continueSaved("one");
  });

  it("brings only this part back after an other part got a better version, and Save keeps each text", async () => {
    await press("button", "Remove part 2");
    await focus(area("Part 1"));
    await press("button", "Improve my text");
    await press("button", "Use version 1");
    await press("button", "Undo");
    expect(parts()).toEqual(["Clearer: one", "two", "three"]);
    await press("button", "Save");
    expect(await saved()).toEqual(["Clearer: one", "three", "two"]);
  });

  it("puts it behind all pieces of the part that the user split in the meantime", async () => {
    const long = "A sentence with words. ".repeat(20).trim();
    await press("button", "Remove part 2");
    await type(area("Part 1"), long);
    await press("button", "Split into a thread");
    await press("button", "Undo");
    const now = parts();
    expect(now.slice(-2)).toEqual(["two", "three"]);
    expect(now.slice(0, -2).join(" ")).toBe(long);
  });

  it("gives a part that has the same draft as a part in the field a draft of its own", async () => {
    await type(area("Part 1"), "one, with an edit");
    await press("button", "Clear");
    await continueSaved("one");
    await press("button", "Undo");
    expect(parts()).toEqual(["one, with an edit", "one", "two", "three"]);
    await press("button", "Save");
    expect(await saved()).toEqual(["one", "one, with an edit", "three", "two"]);
  });
});

describe("Undo goes back step by step", () => {
  it("over two removed parts", async () => {
    await writeThread("one", "two", "three");
    await press("button", "Remove part 3");
    await press("button", "Remove part 2");
    await press("button", "Undo");
    expect(parts()).toEqual(["one", "two"]);
    await press("button", "Undo");
    expect(parts()).toEqual(["one", "two", "three"]);
    expect(canUndo()).toBe(false);
  });

  it("over two Clear, also when the user opened a different draft in the meantime", async () => {
    await type(area(), "an other draft");
    await press("button", "Save");
    await type(area(), "a text that took an hour");
    await press("button", "Clear");
    await type(area(), "b");
    await press("button", "Clear");
    await continueSaved("an other draft");
    await press("button", "Undo");
    await press("button", "Undo");
    expect(parts()).toEqual(["a text that took an hour", "b", "an other draft"]);
  });

  it("stays when a thread did not go out, and ends when it is on X", async () => {
    await writeThread("one", "two", "three");
    await press("button", "Remove part 2");
    const works = api.publishThread;
    api.publishThread = () => Promise.reject(new Error("Publishing is stopped."));
    await confirmPost();
    expect(text()).toContain("Publishing is stopped.");
    expect(parts()).toEqual(["one", "three"]);
    api.publishThread = works;
    await press("button", "Undo");
    expect(parts()).toEqual(["one", "two", "three"]);
    await press("button", "Remove part 2");
    await confirmPost();
    expect(text()).toContain("Posted 2 parts.");
    expect([parts(), canUndo()]).toEqual([[""], false]);
  });

  it("stays when one post did not go out", async () => {
    send = () => ({ status: "failed", error_message: "X was slow" });
    await writeThread("one", "two");
    await press("button", "Save");
    await continueSaved("one");
    await press("button", "Remove part 2");
    await confirmPost();
    expect(text()).toContain("Didn't post: X was slow");
    await press("button", "Undo");
    expect(parts()).toEqual(["one", "two"]);
    await press("button", "Save");
    expect(await saved()).toEqual(["one", "two"]);
  });
});

describe("after a restart of the app", () => {
  it("the text of the user is still there when a version of the AI is in the field", async () => {
    await type(area(), "my own long story");
    await press("button", "Improve my text");
    await press("button", "Use version 2");
    const [version] = parts();
    await restart();
    expect(parts()).toEqual([version]);
    expect(text()).not.toContain("my own long story");
    await press("button", "Undo");
    const list = find("region", "Your earlier text");
    expect(list.textContent).toContain("my own long story");
    await press("button", "Use", list);
    expect(parts()).toEqual(["my own long story"]);
    expect(text()).toContain(version);
    await press("button", "Remove all");
    await press("button", "Undo");
    expect(find("region", "Your earlier text").textContent).toContain(version);
  });

  it("Undo brings back a removed part, a cleared text and a closed list", async () => {
    await writeThread("one", "two", "three");
    await press("button", "Remove part 2");
    await restart();
    await press("button", "Undo");
    expect(parts()).toEqual(["one", "two", "three"]);
    await focus(area("Part 3"));
    await press("button", "Improve my text");
    await press("button", "Use version 1");
    await press("button", "Remove all");
    await press("button", "Clear");
    await restart();
    await press("button", "Undo");
    expect(parts()).toEqual(["one", "two", "Clearer: three"]);
    await press("button", "Undo");
    expect(find("region", "Your earlier text").textContent).toContain("three");
  });

  it("a removed part of a saved thread comes back with its own draft", async () => {
    await writeThread("one", "two");
    await press("button", "Save");
    await continueSaved("one");
    const ids = (await api.savesList()).map(({ draft }: { draft: OgcDraft }) => draft.id).sort();
    await press("button", "Remove part 2");
    await restart();
    await press("button", "Undo");
    await press("button", "Save");
    expect((await api.savesList()).map(({ draft }) => draft.id).sort()).toEqual(ids);
  });
});
