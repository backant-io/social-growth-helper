import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import * as creatorApiModule from "../../lib/creatorApi";
import { scheduleToLocalInput } from "../../lib/creator";
import { createMockCreator } from "../../lib/creatorMock";
import * as picker from "../../lib/pickComposeMedia";
import { clearElementsOnly, clearScreen, find, key, press, settle, show, type } from "../../test/screen";
import { resetCompose } from "./compose";
import { WritePage } from "./WritePage";

let api: ReturnType<typeof createMockCreator>;
const text = () => document.body.textContent ?? "";
const open = () => show(<WritePage tab="queue" go={() => undefined} />);
const time = () => find("textbox", "Day and time") as HTMLInputElement;
const stored = async () => (await api.queueList())[0].scheduled_for;
const nine = new Date(2027, 1, 3, 9, 30);

beforeEach(async () => {
  await clearScreen();
  resetCompose();
  api = createMockCreator();
  vi.spyOn(creatorApiModule, "creatorApi").mockImplementation(() => api);
  await api.queueAdd((await api.createBlank(null, "for later")).id, null);
});

afterEach(() => {
  vi.useRealTimers();
});

describe("a post that X would not take", () => {
  const changeInWrite = async (change: (field: HTMLElement) => Promise<void>) => {
    const other = await api.createBlank(null, "an other draft");
    await api.draftSave(other.id, null, "");
    await open();
    await press("button", "Edit");
    await clearElementsOnly();
    await show(<WritePage tab="write" go={() => undefined} />);
    await change(find("textbox", "Post text"));
    await clearElementsOnly();
    await show(<WritePage tab="drafts" go={() => undefined} />);
    await press("button", "Continue");
    await clearElementsOnly();
    await open();
  };

  it("says in the queue that it is too long, and does not offer Post", async () => {
    await changeInWrite((field) => type(field, "x".repeat(300)));
    expect(text()).toContain("The post has 300 characters. The limit is 280. Select Edit to change it.");
    expect(find("button", "Post").matches(":disabled")).toBe(true);
  });

  it("says in the queue that it needs text next to its image", async () => {
    vi.spyOn(picker, "pickComposeMediaFiles").mockResolvedValue(["/tmp/chart.png"]);
    await changeInWrite(async (field) => {
      await press("button", "Media");
      await type(field, "");
    });
    expect(text()).toContain("The post needs text. The app cannot post an image or a video alone.");
    expect(find("button", "Post").matches(":disabled")).toBe(true);
  });

  it("names the part of a thread", async () => {
    const parts = [await api.createBlank(null, "one"), await api.createBlank(null, "x".repeat(281))];
    await api.queueAddThread(parts.map(({ id }) => id));
    await open();
    expect(text()).toContain("Part 2 has 281 characters. The limit is 280.");
  });

  it("is refused by the preview with the words of Rust", async () => {
    const [long, empty] = [await api.createBlank(null, "x".repeat(281)), await api.createBlank(null, " ")];
    await expect(api.publish(long.id, long.edited_text, [])).rejects.toThrow("the post is 281 characters; the limit is 280");
    await expect(api.publishThread([empty.id, long.id], [" ", long.edited_text], [[], []])).rejects.toThrow("the post is empty");
  });
});

describe("the time of a post in the queue", () => {
  it("is not shown as a date before the user sets it", async () => {
    await open();
    find("region", "No time yet");
    expect(document.querySelector("input[type=datetime-local]")).toBeNull();
    await press("button", "Set a time");
    expect(time().value).not.toBe("");
    await key(time(), { key: "Escape" });
    find("button", "Set a time");
    expect(await stored()).toBeNull();
  });

  it("is stored with Enter", async () => {
    await open();
    await press("button", "Set a time");
    await type(time(), scheduleToLocalInput(nine.toISOString()));
    await key(time(), { key: "Enter" });
    expect(Date.parse((await stored()) ?? "")).toBe(nine.getTime());
    find("region", "Wednesday, Feb 3");
  });

  it("is not lost when the user leaves the page with a shortcut", async () => {
    await open();
    await press("button", "Set a time");
    await type(time(), scheduleToLocalInput(nine.toISOString()));
    await clearElementsOnly();
    await settle();
    expect(Date.parse((await stored()) ?? "")).toBe(nine.getTime());
  });

  it("stays empty when the user leaves the field without a change", async () => {
    await open();
    await press("button", "Set a time");
    await act(async () => time().blur());
    await settle();
    expect(await stored()).toBeNull();
    find("button", "Set a time");
    await press("button", "Set a time");
    await type(time(), scheduleToLocalInput(nine.toISOString()));
    await act(async () => time().blur());
    await settle();
    expect(Date.parse((await stored()) ?? "")).toBe(nine.getTime());
  });

  it("is the best time when the user selects this button after a different time", async () => {
    vi.useFakeTimers({ toFake: ["Date"], now: new Date(2027, 1, 1, 8) });
    await open();
    await press("button", "Set a time");
    await type(time(), scheduleToLocalInput(nine.toISOString()));
    await press("button", /^Best time: /);
    expect(new Date((await stored()) ?? "").getHours()).toBe(10);
    expect(Date.parse((await stored()) ?? "")).not.toBe(nine.getTime());
  });

  it("does not change when the user only looks at the field and leaves", async () => {
    await open();
    await press("button", "Set a time");
    await clearElementsOnly();
    await settle();
    expect(await stored()).toBeNull();
  });
});

it("shows the best times when the queue is empty also", async () => {
  await api.discard((await api.queueList())[0].draft_id);
  await open();
  expect(text()).toContain("The queue is empty");
  expect(text()).toContain("Best times for you: 10 am, 6 pm");
});

it("moves a post to Ready now when its time comes, without a click", async () => {
  vi.useFakeTimers({ now: nine.getTime() - 60_000 });
  await api.queueReschedule((await api.queueList())[0].id, nine.toISOString());
  await open();
  find("region", "Today");
  await act(async () => vi.advanceTimersByTime(90_000));
  await settle();
  find("region", "Ready now");
});
