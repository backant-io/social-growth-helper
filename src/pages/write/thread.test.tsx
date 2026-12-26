import { act } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import * as apiModule from "../../lib/api";
import * as creatorApiModule from "../../lib/creatorApi";
import { createMockCreator } from "../../lib/creatorMock";
import type { OgcDraft } from "../../lib/types";
import { clearElementsOnly, clearScreen, find, press, settle, show, type } from "../../test/screen";
import { TodayPage } from "../today/TodayPage";
import { resetCompose } from "./compose";
import { WritePage } from "./WritePage";

type Answer = Pick<OgcDraft, "status"> & Partial<OgcDraft>;

let api: ReturnType<typeof createMockCreator>;
let answer: (result: Answer) => void;
let pages: Map<string, Set<() => void>>;
const text = () => document.body.textContent ?? "";
const progress = () => [...find("region", "Your thread goes out").querySelectorAll("li")].map((row) => row.textContent);
const tell = async () => {
  await act(async () => pages.get("publish:thread")?.forEach((tellPage) => tellPage()));
  await settle();
};
const finish = async (result: Answer) => {
  answer(result);
  await settle();
  await tell();
};
const onX = (id: number): Answer => ({ status: "published", published_url: `https://x.com/you/status/${id}`, published_at: "2026-12-20T12:00:00Z" });

beforeEach(async () => {
  await clearScreen();
  resetCompose();
  pages = new Map();
  api = createMockCreator(() => new Promise((resolve) => (answer = resolve)));
  vi.spyOn(creatorApiModule, "creatorApi").mockImplementation(() => api);
  vi.spyOn(apiModule, "listen").mockImplementation(async (name, handler) => {
    const readers = pages.get(name) ?? new Set();
    const reader = () => handler(undefined as never);
    pages.set(name, readers.add(reader));
    return () => readers.delete(reader);
  });
  await show(<WritePage tab="write" go={() => undefined} />);
  await type(find("textbox", "Post text"), "one");
  for (const words of ["two", "three"]) {
    await press("button", "Add part");
    await type(find("textbox", `Part ${words === "two" ? 2 : 3}`), words);
  }
});

const startThread = async () => {
  await press("button", "Post");
  await press("button", "Post", find("dialog", "Post these 3 parts to X?"));
  await tell();
};

describe("a thread that goes out", () => {
  it("shows the state of each part in Write, in the queue and in Today", async () => {
    await startThread();
    expect(progress()).toEqual(["Part 1Goes out now", "Part 2Waits", "Part 3Waits"]);
    await finish(onX(700));
    for (const page of [<WritePage tab="write" go={() => undefined} />, <WritePage tab="queue" go={() => undefined} />, <TodayPage go={() => undefined} isSetupOpen={false} onSetup={() => undefined} />]) {
      await clearElementsOnly();
      await show(page);
      expect(progress()).toEqual(["Part 1On X · View on X", "Part 2Goes out now", "Part 3Waits"]);
      expect(text()).toContain("1 of 3 parts on X");
    }
    await finish(onX(701));
    await finish(onX(702));
    expect(document.querySelector('[aria-label="Your thread goes out"]')).toBeNull();
  });

  it("keeps the parts back that are not out yet when the user stops it", async () => {
    await startThread();
    await press("button", "Stop the rest");
    expect(progress()).toEqual(["Part 1Goes out now", "Part 2Not sent", "Part 3Not sent"]);
    expect(() => find("button", "Stop the rest")).toThrow("No button");
    await finish(onX(700));
    expect(document.querySelector('[aria-label="Your thread goes out"]')).toBeNull();
    expect([...document.querySelectorAll("textarea")].map(({ value }) => value)).toEqual(["two", "three"]);
    find("button", "Post the rest");
  });

  it.each([
    ["Write", <WritePage tab="write" go={() => undefined} />],
    ["Today", <TodayPage go={() => undefined} isSetupOpen={false} onSetup={() => undefined} />],
  ])("gives one Try again in %s when its state cannot be read", async (_, page) => {
    await startThread();
    const read = vi.spyOn(api, "threadProgress").mockRejectedValue(new Error("The database is locked."));
    await clearElementsOnly();
    await show(page);
    expect(text().split("The app could not read")).toHaveLength(2);
    expect(text()).not.toContain("The database is locked.");
    read.mockRestore();
    await press("button", "Try again");
    expect(progress()).toEqual(["Part 1Goes out now", "Part 2Waits", "Part 3Waits"]);
    expect(text()).not.toContain("The app could not read");
  });

  it("says why when it cannot stop", async () => {
    await startThread();
    vi.spyOn(api, "stopThread").mockRejectedValue(new Error("This thread does not go out now."));
    await press("button", "Stop the rest");
    expect(text()).toContain("This thread does not go out now.");
  });
});

describe("while a thread waits between its parts", () => {
  const field = () => find("textbox", "Post text") as HTMLTextAreaElement;
  const words = () => [...document.querySelectorAll("textarea")].map(({ value }) => value);
  const queue = async () => (await api.queueList()).map(({ draft }) => draft.edited_text);
  const openTab = async (tab: "write" | "queue" | "drafts") => {
    await clearElementsOnly();
    await show(<WritePage tab={tab} go={() => undefined} />);
  };

  beforeEach(async () => {
    const other = await api.createBlank(null, "an other draft");
    await api.draftSave(other.id, null, "");
    await startThread();
    await finish(onX(700));
    expect(progress()).toEqual(["Part 1On X · View on X", "Part 2Goes out now", "Part 3Waits"]);
  });

  it("the user can write, save, queue and open a different text", async () => {
    expect([field().value, field().readOnly]).toEqual(["", false]);
    await type(field(), "a new post");
    await press("button", "Save");
    expect((await api.savesList()).map(({ draft }) => draft.edited_text).sort()).toEqual(["a new post", "an other draft"]);
    await openTab("drafts");
    await press("button", "Continue", [...document.querySelectorAll("li")].find((row) => row.textContent?.includes("an other draft")));
    await openTab("write");
    expect(field().value).toBe("an other draft");
    await finish(onX(701));
    await finish(onX(702));
    expect(text()).toContain("Posted 3 parts.");
    expect(field().value).toBe("an other draft");
  });

  it("the queue does not offer the thread, and its other posts can change", async () => {
    await api.queueAdd((await api.createBlank(null, "for later")).id, null);
    await openTab("queue");
    find("tab", "Queue (1)");
    await press("button", "Move to drafts");
    expect(text()).toContain("The queue is empty");
    expect(progress()).toHaveLength(3);
    await finish({ status: "failed", error_message: "X was slow" });
    find("tab", "Queue (1)");
    expect(text()).toContain("Didn't post: X was slow");
    expect(await queue()).toEqual(["two", "three"]);
  });

  it("Today does not call it a post that is ready", async () => {
    const isReady = async () => {
      await clearElementsOnly();
      await show(<TodayPage go={() => undefined} isSetupOpen={false} onSetup={() => undefined} />);
      return text().includes("A post from your queue is ready");
    };
    expect(await isReady()).toBe(false);
    await finish({ status: "failed", error_message: "X was slow" });
    expect(await isReady()).toBe(true);
  });

  it("a failure keeps the new text in the field, and says that the rest is in the queue", async () => {
    await type(field(), "a new post");
    await finish({ status: "failed", error_message: "X was slow" });
    await type(field(), "a new post, longer");
    expect(words()).toEqual(["a new post, longer"]);
    expect(find("button", "Open the queue").parentElement?.textContent).toContain("Didn't post: X was slow");
    expect(await queue()).toEqual(["two", "three"]);
    await openTab("queue");
    await press("button", "Post");
    await press("button", "Post", find("dialog", "Post these 2 parts to X?"));
    await finish(onX(701));
    await finish(onX(702));
    await openTab("write");
    expect(words()).toEqual(["a new post, longer"]);
    expect(text()).not.toContain("X was slow");
  });

  it("a failure brings the thread back into an empty field", async () => {
    await finish({ status: "failed", error_message: "X was slow" });
    expect(words()).toEqual(["two", "three"]);
    expect(text()).toContain("Didn't post: X was slow");
    find("button", "Post the rest");
  });

  it("the rest is in the queue after a restart of the app", async () => {
    resetCompose();
    await openTab("write");
    expect(field().value).toBe("");
    expect(await queue()).toContain("three");
  });
});

it("a thread that goes out from the queue does not stop the other posts there", async () => {
  await press("button", "Queue");
  await api.queueAdd((await api.createBlank(null, "for later")).id, "2027-01-01T09:00:00Z");
  await clearElementsOnly();
  await show(<WritePage tab="queue" go={() => undefined} />);
  const row = (words: string) => [...document.querySelectorAll("li")].find((item) => item.textContent?.includes(words));
  await press("button", "Post", row("Thread, 3 parts"));
  await press("button", "Post", find("dialog", "Post these 3 parts to X?"));
  await tell();
  expect(row("Thread, 3 parts")).toBeUndefined();
  await press("button", "Move to drafts", row("for later"));
  expect((await api.savesList()).map(({ draft }) => draft.edited_text)).toEqual(["for later"]);
});

describe("the wait between the parts", () => {
  const wait = () => document.querySelector("select");
  const choose = async (seconds: string) => {
    const field = wait();
    if (!field) throw new Error("no wait on the page");
    await act(async () => {
      field.value = seconds;
      field.dispatchEvent(new Event("change", { bubbles: true }));
    });
    await settle();
  };

  it("is on the page of a thread, can change there, and changes no other setting", async () => {
    const before = await api.saveSettings({ similarity_threshold: 0.7, max_chars: 900, thread_delay_sec: 60 });
    expect(wait()?.selectedOptions[0].textContent).toBe("1 minute");
    await choose("300");
    expect(await api.settings()).toEqual({ ...before, thread_delay_sec: 300 });
    expect(wait()?.selectedOptions[0].textContent).toBe("5 minutes");
  });

  it("is not there for one post", async () => {
    await press("button", "Remove part 3");
    await press("button", "Remove part 2");
    expect(wait()).toBeNull();
  });

  it("shows a value that is not in the list", async () => {
    await api.saveSettings({ ...(await api.settings()), thread_delay_sec: 45 });
    await clearElementsOnly();
    await show(<WritePage tab="write" go={() => undefined} />);
    expect(wait()?.selectedOptions[0].textContent).toBe("45 seconds");
  });
});
