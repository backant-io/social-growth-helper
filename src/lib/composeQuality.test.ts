import { describe, expect, it } from "vitest";
import {
  composeQualityFlags,
  hashtagCount,
  isEngagementBait,
  isHashtagStuffing,
} from "./composeQuality";

describe("composeQuality", () => {
  it("flags engagement asks without blocking language", () => {
    expect(isEngagementBait("Big news! Reply YES and I'll send it.")).toBe(true);
    expect(isEngagementBait("Shipped the parser today, RT if you agree")).toBe(true);
    expect(isEngagementBait("Like if you want the template")).toBe(true);
    expect(isEngagementBait("Drop your email and I'll DM the link")).toBe(true);
    expect(isEngagementBait("Replying to everyone later today with notes.")).toBe(false);
    expect(isEngagementBait("We shipped the pricing page this week.")).toBe(false);
  });

  it("counts hashtags and flags stuffing at three", () => {
    expect(hashtagCount("plain text")).toBe(0);
    expect(hashtagCount("one #rust tip")).toBe(1);
    expect(hashtagCount("#a #b #c")).toBe(3);
    expect(hashtagCount("# alone")).toBe(0);
    expect(isHashtagStuffing("ship #rust #tauri #desktop")).toBe(true);
    expect(isHashtagStuffing("ship #rust #tauri")).toBe(false);
  });

  it("returns calm warn-only copy for Compose", () => {
    expect(composeQualityFlags("Clean draft about shipping.")).toEqual([]);
    expect(composeQualityFlags("Reply YES for the deck")).toEqual([
      "Looks like an engagement ask. X often devalues these.",
    ]);
    expect(composeQualityFlags("#a #b #c tip")).toEqual([
      "Three or more hashtags — that can look like stuffing.",
    ]);
    expect(composeQualityFlags("RT if you agree #a #b #c")).toEqual([
      "Looks like an engagement ask. X often devalues these.",
      "Three or more hashtags — that can look like stuffing.",
    ]);
  });
});
