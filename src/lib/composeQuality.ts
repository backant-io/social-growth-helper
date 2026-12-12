/**
 * Deterministic Compose flags for engagement asks and hashtag stuffing.
 * Warn-only — never blocks Post; Publish confirm stays the ownership gate.
 * Patterns mirror Research bait phrases + Scout engagement-bait intent.
 */

const BAIT_PHRASES = [
  "reply yes",
  "reply with",
  "comment yes",
  "comment below",
  "drop your",
  "rt if",
  "retweet if",
  "like if",
  "like this if",
  "follow me",
  "follow for",
  "tag a friend",
  "tag someone",
  "for the link",
  "and i'll send",
  "and i'll dm",
] as const;

/** Hashtag stuffing threshold — Research treats ≥3 as an avoid reason. */
export const HASHTAG_STUFFING_MIN = 3;

export function hashtagCount(text: string): number {
  return text.split(/\s+/).filter((w) => w.startsWith("#") && w.length > 1).length;
}

export function isHashtagStuffing(text: string): boolean {
  return hashtagCount(text) >= HASHTAG_STUFFING_MIN;
}

export function isEngagementBait(text: string): boolean {
  const lower = text.toLowerCase();
  return BAIT_PHRASES.some((p) => lower.includes(p));
}

/** Calm one-line warnings for the draft row and Post confirm. Empty when clean. */
export function composeQualityFlags(text: string): string[] {
  const flags: string[] = [];
  if (isEngagementBait(text)) {
    flags.push("Looks like an engagement ask. X often devalues these.");
  }
  if (isHashtagStuffing(text)) {
    flags.push("Three or more hashtags — that can look like stuffing.");
  }
  return flags;
}
