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

  it("says why when it cannot stop", async () => {
    await startThread();
    vi.spyOn(api, "stopThread").mockRejectedValue(new Error("This thread does not go out now."));
    await press("button", "Stop the rest");
    expect(text()).toContain("This thread does not go out now.");
  });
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
    const before = await api.settings();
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
