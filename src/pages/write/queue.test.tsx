import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import * as creatorApiModule from "../../lib/creatorApi";
import { scheduleToLocalInput } from "../../lib/creator";
import { createMockCreator } from "../../lib/creatorMock";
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
