import { describe, expect, it } from "vitest";
import { charInfo, compactCount, editDistance, factorLabel, filterCommands, formatDuration, matchShortcut, sectionShortcut, normalizeBundle, replyInFlight, repostMenuOptions, publishLine, relativeTime, scoreLine, sessionCounts, stepSummary, toggleInBundle } from "./logic";
import { SECTIONS } from "../components/sections";

describe("bundles", () => {
  it("orders actions and keeps one text action", () => {
    expect(normalizeBundle(["reply", "like", "follow"])).toEqual(["like", "follow", "reply"]);
    expect(normalizeBundle(["quote", "reply"])).toEqual(["reply"]);
  });

  it("selecting a text action replaces the other one", () => {
    expect(toggleInBundle(["like", "reply"], "quote")).toEqual(["like", "quote"]);
    expect(toggleInBundle(["like", "quote"], "quote")).toEqual(["like"]);
    expect(toggleInBundle([], "bookmark")).toEqual(["bookmark"]);
  });
});

describe("text helpers", () => {
  it("counts code points and flags overflow", () => {
    expect(charInfo("hi 👋")).toMatchObject({ count: 5, over: false });
    expect(charInfo(`${"x".repeat(156)} https://example.com/${"p".repeat(160)}`)).toMatchObject({ count: 180, over: false });
    expect(charInfo("x".repeat(281)).over).toBe(true);
    expect(charInfo("abc", 5).remaining).toBe(2);
  });

  it("computes edit distance", () => {
    expect(editDistance("kitten", "sitting")).toBe(3);
    expect(editDistance("", "abc")).toBe(3);
    expect(editDistance("same", "same")).toBe(0);
  });

  it("formats durations and counts", () => {
    expect(formatDuration(45)).toBe("45s");
    expect(formatDuration(600)).toBe("10m");
    expect(formatDuration(3900)).toBe("1h 5m");
    expect(compactCount(1250)).toBe("1.3K");
    expect(compactCount(12)).toBe("12");
  });
});

describe("relativeTime", () => {
  const now = Date.parse("2026-11-27T12:00:00Z");
  it("formats the age like X does", () => {
    expect(relativeTime("2026-11-27T11:59:50Z", now)).toBe("now");
    expect(relativeTime("2026-11-27T11:48:00Z", now)).toBe("12m");
    expect(relativeTime("2026-11-27T09:00:00Z", now)).toBe("3h");
    expect(relativeTime("2026-11-20T09:00:00Z", now)).toBe("Nov 20");
    expect(relativeTime("2025-03-02T09:00:00Z", now)).toBe("Mar 2, 2025");
    expect(relativeTime(null, now)).toBe("");
    expect(relativeTime("nope", now)).toBe("");
  });
});

describe("shortcuts", () => {
  it("opens the palette and each page of the sidebar from any field", () => {
    const field = { tagName: "TEXTAREA" };
    expect(matchShortcut({ key: "k", metaKey: true, target: field })).toBe("palette");
    expect(SECTIONS.map((_, index) => sectionShortcut({ key: String(index + 1), ctrlKey: true, target: field }))).toEqual(SECTIONS.map(({ id }) => id));
    expect(sectionShortcut({ key: "9", metaKey: true })).toBeNull();
    expect(sectionShortcut({ key: "1" })).toBeNull();
  });

  it("leaves Enter to the button or link that has the focus", () => {
    expect(matchShortcut({ key: "Enter", target: { tagName: "BUTTON" } })).toBeNull();
    expect(matchShortcut({ key: "Enter", target: { tagName: "BODY" } })).toBe("open");
  });

  it("ignores plain keys while typing", () => {
    expect(matchShortcut({ key: "j", target: { tagName: "TEXTAREA" } })).toBeNull();
    expect(matchShortcut({ key: "d", target: { tagName: "INPUT" } })).toBeNull();
    expect(matchShortcut({ key: "j", target: { tagName: "BODY" } })).toBe("next");
    expect(matchShortcut({ key: "d" })).toBe("dismiss");
  });
});

describe("palette and steps", () => {
  const cmds = [
    { id: "a", label: "Start scout session" },
    { id: "b", label: "Open Scout" },
  ];
  it("filters by every word", () => {
    expect(filterCommands(cmds, "open scout").map((c) => c.id)).toEqual(["b"]);
    expect(filterCommands(cmds, "")).toHaveLength(2);
    expect(filterCommands(cmds, "zzz")).toHaveLength(0);
  });

  it("summarises publish progress", () => {
    const s = stepSummary([
      { action: "like", status: "done", detail: null },
      { action: "reply", status: "uncertain", detail: "Not confirmed yet" },
    ]);
    expect(s).toMatchObject({ done: 1, total: 2 });
    expect(s.blocked?.action).toBe("reply");
  });
});

describe("scoreLine", () => {
  it("reads as a quiet line: score then up to two humanised signals", () => {
    expect(factorLabel("high_saves")).toBe("High saves");
    expect(factorLabel("3.4x-reach")).toBe("3.4x reach");
    expect(scoreLine(90.6, ["small_account", "breakout", "early_wave"])).toBe("Score 91 · Small account · Breakout");
    expect(scoreLine(72, [])).toBe("Score 72");
  });
});

describe("repost menu", () => {
  it("offers exactly Repost and Quote, like X", () => {
    expect(repostMenuOptions(false)).toEqual([
      { id: "repost", label: "Repost" },
      { id: "quote", label: "Quote" },
    ]);
  });

  it("turns Repost into Undo repost once reposted", () => {
    expect(repostMenuOptions(true).map((o) => o.label)).toEqual(["Undo repost", "Quote"]);
  });
});

describe("publishLine", () => {
  it("uses only short calm status lines", () => {
    expect(publishLine("published")).toEqual({ text: "Posted", action: null });
    expect(publishLine("publishing")).toEqual({ text: "Checking…", action: null });
    expect(publishLine("queued_for_publish")).toEqual({ text: "Checking…", action: null });
    expect(publishLine("unconfirmed")).toEqual({ text: "Not confirmed yet", action: null });
    expect(publishLine("published", "Not done: like.")).toEqual({ text: "Posted", action: null, reason: "Not done: like." });
    expect(publishLine("failed", "the composer did not open")).toEqual({ text: "Didn't post", action: "Try again", reason: "the composer did not open" });
    expect(publishLine("draft")).toBeNull();
  });

  it("hides a reply while it is sending or being checked", () => {
    expect(replyInFlight("queued_for_publish")).toBe(true);
    expect(replyInFlight("publishing")).toBe(true);
    expect(replyInFlight("unconfirmed")).toBe(false);
    expect(replyInFlight("failed")).toBe(false);
    expect(replyInFlight("published")).toBe(false);
  });

  it("never tells the user to go check X", () => {
    const all = [publishLine("published"), publishLine("publishing"), publishLine("unconfirmed"), publishLine("failed", "x")];
    for (const l of all) expect(`${l?.text} ${l?.action}`).not.toMatch(/check (x|your)|profile|look at/i);
  });
});

describe("sessionCounts", () => {
  const old = [{ session_id: "old" }, { session_id: "old" }];
  const prog = (session_id: string, queued: number, target: number | null = 5) => ({ session_id, queued, target });

  it("starts a fresh session at 0 even when earlier sessions left open posts", () => {
    expect(sessionCounts(null, old, "new", 1)).toEqual({ found: 0, goal: 1 });
  });

  it("counts only queue items from the current session when progress is not yet available", () => {
    expect(sessionCounts(null, [...old, { session_id: "new" }], "new", 5)).toEqual({ found: 1, goal: 5 });
  });

  it("reports live progress for the current session", () => {
    expect(sessionCounts(prog("new", 3), old, "new", 20)).toEqual({ found: 3, goal: 5 });
  });

  it("ignores stale progress from another session", () => {
    expect(sessionCounts(prog("old", 4, 10), old, "new", 5)).toEqual({ found: 0, goal: 5 });
  });

  it("reports 0 when no session is active", () => {
    expect(sessionCounts(null, old, null, 5)).toEqual({ found: 0, goal: 5 });
  });
});
