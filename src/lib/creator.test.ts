import { describe, expect, it } from "vitest";
import {
  xPostUrl,
  candidateInsights,
  canEdit,
  statusLabel,
  fillSkeleton,
  fileName,
  mediaChipLabel,
  mediaKindFromPath,
  postConfirmMediaLine,
  percent,
  postLength,
  readableSkeleton,
  templateBody,
  bestTimeHourLabel,
  nextBestTime,
  outlineParts,
  queueDays,
  queueIsDue,
  savedEntries,
  scheduleFromLocalInput,
  scheduleToLocalInput,
  similarityNote,
  slotKeys,
  spacedThreadSchedules,
  syncSlots,
  threadTopic,
  threadWaitRemaining,
} from "./creator";
import type { OgcDraft, PostQueueItem } from "./types";
import { creatorApi } from "./creatorApi";

describe("postLength", () => {
  it("counts every link as 23 characters", () => {
    expect(postLength("hi https://example.com/a/very/long/path?x=1 there")).toBe("hi  there".length + 23);
  });
  it("counts emoji as one character each", () => {
    expect(postLength("a😀b")).toBe(3);
  });
});

describe("skeletons", () => {
  it("lists unique slot keys in order", () => {
    expect(slotKeys("{a} then {b} then {a}")).toEqual(["a", "b"]);
  });
  it("fills what is provided and leaves the rest visible", () => {
    expect(fillSkeleton("{belief} is wrong. {reason}", { belief: " hustle ", reason: "" })).toBe("hustle is wrong. {reason}");
  });
  it("keeps existing slot labels when the skeleton changes", () => {
    const out = syncSlots("{a} {c}", [{ key: "a", label: "Alpha", hint: "h" }, { key: "b", label: "Beta", hint: "" }]);
    expect(out).toEqual([{ key: "a", label: "Alpha", hint: "h" }, { key: "c", label: "c", hint: "" }]);
  });
  it("reads a skeleton as slot labels, not braces", () => {
    expect(readableSkeleton("Unpopular opinion: {belief} is wrong.\n\n{reason}", [{ key: "belief", label: "Popular belief" }, { key: "reason", label: "Why it is wrong" }])).toBe(
      "Unpopular opinion: Popular belief is wrong.\n\nWhy it is wrong",
    );
  });
  it("prefers a real example post over the skeleton", () => {
    expect(templateBody({ skeleton: "{belief}", slots: [{ key: "belief", label: "Belief" }], example_texts: ["  Hustle is wrong.  "] })).toBe("Hustle is wrong.");
    expect(templateBody({ skeleton: "{belief}", slots: [{ key: "belief", label: "Belief" }] })).toBe("Belief");
  });
});

describe("fileName", () => {
  it("takes the last segment as the file name", () => {
    expect(fileName("/a/b/c.png")).toBe("c.png");
    expect(fileName("C:\\a\\c.png")).toBe("c.png");
  });
});

describe("compose media labels", () => {
  it("classifies gif, video and image paths", () => {
    expect(mediaKindFromPath("/tmp/demo.gif")).toBe("gif");
    expect(mediaKindFromPath("/tmp/clip.MP4")).toBe("video");
    expect(mediaKindFromPath("chart.webp")).toBe("image");
  });

  it("labels chips and confirm lines calmly", () => {
    expect(mediaChipLabel("/a/loop.gif")).toBe("GIF · loop.gif");
    expect(postConfirmMediaLine(["/a/x.gif"])).toBe("With 1 GIF");
    expect(postConfirmMediaLine(["/a/1.png", "/a/2.jpg"])).toBe("With 2 images");
    expect(postConfirmMediaLine(["/a/1.png", "/a/v.mov"])).toBe("With 1 image and a video");
  });
});

describe("labels", () => {
  it("formats percentages", () => {
    expect(percent(0.256)).toBe("26%");
    expect(percent(null)).toBe("n/a");
  });
  it("warns at or above the threshold", () => {
    expect(similarityNote(0.5, 0.5).tone).toBe("warn");
    expect(similarityNote(0.49, 0.5).tone).toBe("ok");
    expect(similarityNote(null, 0.5).tone).toBe("none");
  });
  it("only lets unposted drafts be edited", () => {
    expect(["variant", "draft", "failed"].every((s) => canEdit(s as never))).toBe(true);
    expect(["publishing", "published", "unconfirmed", "discarded"].some((s) => canEdit(s as never))).toBe(false);
  });
});

describe("candidateInsights", () => {
  const base = { author_followers: 4200, virality_score: 74.4, metrics: { likes: 1800, reposts: 210, replies: 95, bookmarks: 420, views: 190000 } };
  it("reports virality, reach, engagement and saves per like", () => {
    const got = Object.fromEntries(candidateInsights(base).map((i) => [i.label, i.value]));
    expect(got).toEqual({ Virality: "74", Reach: "45x followers", Engagement: "1.3%", "Saves per like": "23%" });
  });
  it("leaves out what the data cannot support", () => {
    const got = candidateInsights({ author_followers: null, virality_score: 50, metrics: { likes: 0, reposts: 1, replies: 0, bookmarks: 0, views: null } });
    expect(got.map((i) => i.label)).toEqual(["Virality"]);
  });
});

describe("xPostUrl", () => {
  it("builds a permalink and falls back to /i/status for odd handles", () => {
    expect(xPostUrl("@bob", "2")).toBe("https://x.com/bob/status/2");
    expect(xPostUrl("", "2")).toBe("https://x.com/i/status/2");
    expect(xPostUrl("not a handle", "2")).toBe("https://x.com/i/status/2");
    expect(xPostUrl("webdevcody", "webdevcody-4h")).toBe("");
  });
});

describe("statusLabel", () => {
  it("uses short calm outcome lines with no advice", () => {
    expect(statusLabel("published")).toBe("Posted");
    expect(statusLabel("publishing")).toBe("Checking…");
    expect(statusLabel("unconfirmed")).toBe("Not confirmed yet");
    expect(statusLabel("failed")).toBe("Didn't post");
  });
});

describe("post queue helpers", () => {
  const now = new Date(2026, 11, 20, 12, 0);
  const at = (day: number, hour: number) => new Date(2026, 11, day, hour).toISOString();
  const queued = (id: string, scheduled_for: string | null, thread: [string, number] | null = null): PostQueueItem => ({ id, draft_id: `d-${id}`, scheduled_for, position: 1, created_at: "", thread_id: thread?.[0] ?? null, thread_index: thread?.[1] ?? null, earlier_parts: [], draft: { edited_text: id } as OgcDraft });

  it("groups the queue by day and keeps a thread as one entry in its order", () => {
    const days = queueDays([queued("none", null), queued("late", at(20, 9)), queued("b", at(20, 18), ["t", 1]), queued("a", at(20, 18), ["t", 0]), queued("next", at(21, 10)), queued("far", at(25, 10))], now);
    expect(days.map(({ label }) => label)).toEqual(["No time yet", "Ready now", "Today", "Tomorrow", "Friday, Dec 25"]);
    expect(days[2].entries.map(({ items }) => items.map(({ id }) => id))).toEqual([["a", "b"]]);
  });

  it("is due without a time or after its time", () => {
    expect(queueIsDue([queued("a", at(20, 9))], now.getTime())).toBe(true);
    expect(queueIsDue([queued("a", null)], now.getTime())).toBe(true);
    expect(queueIsDue([queued("a", at(20, 13))], now.getTime())).toBe(false);
  });

  it("takes the next best hour that is free", () => {
    const hours = [{ hour: 18 }, { hour: 10 }];
    expect(nextBestTime(hours, [], now)).toEqual(new Date(2026, 11, 20, 18));
    expect(nextBestTime(hours, [at(20, 18)], now)).toEqual(new Date(2026, 11, 21, 10));
    expect(nextBestTime([], [], now)).toBeNull();
  });

  it("keeps the parts of a saved thread in one entry", () => {
    const save = (id: string, topic: string) => ({ id, draft_id: id, format_id: null, topic, updated_at: "", created_at: "", draft: {} as OgcDraft });
    const entries = savedEntries([save("two", threadTopic("t1", 1)), save("alone", "pricing"), save("one", threadTopic("t1", 0))]);
    expect(entries.map((entry) => entry.map(({ id }) => id))).toEqual([["one", "two"], ["alone"]]);
  });

  it("makes parts from a numbered plan only", () => {
    expect(outlineParts("1. Open\n2) One example\n3. Close")).toEqual(["Open", "One example", "Close"]);
    expect(outlineParts("A post about 2. grade maths")).toEqual(["A post about 2. grade maths"]);
  });

  it("round-trips a local datetime for reschedule", () => {
    const local = scheduleToLocalInput("2030-01-02T15:30:00.000Z");
    expect(local).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/);
    expect(scheduleFromLocalInput("")).toBeNull();
    expect(scheduleFromLocalInput(local)).toMatch(/Z$/);
  });

  it("labels best-time hours without inventing a 9am default", () => {
    expect(bestTimeHourLabel(0)).toBe("midnight");
    expect(bestTimeHourLabel(12)).toBe("noon");
    expect(bestTimeHourLabel(9)).toBe("9 am");
    expect(bestTimeHourLabel(18)).toBe("6 pm");
  });
});

describe("thread delay", () => {
  it("spaces later thread slots by the configured gap", () => {
    const now = new Date("2023-11-14T22:13:20Z");
    const slots = spacedThreadSchedules(3, 90, now);
    expect(slots[0]).toBeNull();
    expect(slots[1]).toBe("2023-11-14T22:14:50Z");
    expect(slots[2]).toBe("2023-11-14T22:16:20Z");
    expect(spacedThreadSchedules(3, 0, now).every((s) => s === null)).toBe(true);
  });

  it("waits between consecutive thread parts until the gap elapses", () => {
    const published = "1970-01-01T00:01:00Z";
    expect(threadWaitRemaining(published, 60, new Date(90_000))).toBe(30);
    expect(threadWaitRemaining(published, 60, new Date(120_000))).toBe(0);
    expect(threadWaitRemaining(null, 60, new Date())).toBe(0);
  });

  it("persists thread_delay_sec and applies it when queueing a thread", async () => {
    const api = creatorApi();
    const saved = await api.saveSettings({ similarity_threshold: 0.5, max_chars: 280, thread_delay_sec: 45 });
    expect(saved.thread_delay_sec).toBe(45);
    expect((await api.settings()).thread_delay_sec).toBe(45);

    const a = await api.createBlank(null, "thread part one");
    const b = await api.createBlank(null, "thread part two");
    const items = await api.queueAddThread([a.id, b.id]);
    expect(items).toHaveLength(2);
    expect(items[0].scheduled_for).toBeNull();
    expect(items[1].scheduled_for).toBeTruthy();
    expect(items[0].thread_id).toBe(items[1].thread_id);
    expect(items[0].thread_index).toBe(0);
    expect(items[1].thread_index).toBe(1);
    const gapSec = (Date.parse(items[1].scheduled_for!) - Date.now()) / 1000;
    expect(gapSec).toBeGreaterThan(40);
    expect(gapSec).toBeLessThan(50);
    // Ownership: queueing never publishes.
    expect(items.every((i) => i.draft.user_approved_at === null)).toBe(true);
    expect(items.every((i) => i.draft.status === "draft" || i.draft.status === "variant")).toBe(true);
  });
});
