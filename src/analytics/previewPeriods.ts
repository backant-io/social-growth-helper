import type { CoveredDays, PeriodOverview, WidgetSpec } from "./types";

const PREVIEW_NOW = "2026-11-27T10:00:00Z";
const DAY_MS = 86_400_000;
export const daysBefore = (days: number) => new Date(Date.parse(PREVIEW_NOW) - days * DAY_MS).toISOString();

export const PREVIEW_PERIOD_OVERVIEWS: Record<7 | 30, PeriodOverview> = {
  7: {
    period_days: 7,
    period_label: "7D",
    since: "2026-11-20T10:00:00Z",
    captured_at: PREVIEW_NOW,
    impressions: 31500,
    engagements: 1543,
    engagement_rate: 4.9,
    profile_visits: 420,
    followers_total: 4465,
    follower_delta: 25,
    followers_since: "2026-11-20T10:00:00Z",
    followers_at: PREVIEW_NOW,
    new_follows: 29,
    unfollows: 4,
    likes: 810,
    replies: 145,
    reposts: 52,
    bookmarks: 132,
    source: "dom_fallback",
  },
  30: {
    period_days: 30,
    period_label: "4W",
    since: "2026-10-30T10:00:00Z",
    captured_at: PREVIEW_NOW,
    impressions: 142300,
    engagements: 5976,
    engagement_rate: 4.2,
    profile_visits: 1800,
    followers_total: 4465,
    follower_delta: 127,
    followers_since: "2026-10-28T10:00:00Z",
    followers_at: PREVIEW_NOW,
    new_follows: 160,
    unfollows: 33,
    likes: 3120,
    replies: 540,
    reposts: 215,
    bookmarks: 488,
    source: "dom_fallback",
  },
};

export function previewCovers(spec: WidgetSpec, windowDays: number): CoveredDays {
  if (spec.view !== "v_analytics_account_overview") return { since: daysBefore(windowDays), until: PREVIEW_NOW };
  const { since, captured_at, followers_since } = PREVIEW_PERIOD_OVERVIEWS[windowDays <= 7 ? 7 : 30];
  return { since: spec.metrics[0]?.column === "follower_delta" ? followers_since : since, until: captured_at };
}

export function previewActivity(windowDays: number) {
  const isWeek = windowDays <= 7;
  return {
    scouted_posts: isWeek ? 9 : 24,
    evaluated_posts: isWeek ? 9 : 24,
    queued_posts: isWeek ? 2 : 6,
    drafted_replies: isWeek ? 3 : 6,
    drafted_ogc: isWeek ? 1 : 3,
    engagement_actions: isWeek ? 5 : 14,
    likes_given: isWeek ? 4 : 9,
    bookmarks_saved: isWeek ? 1 : 3,
    reposts_made: isWeek ? 0 : 1,
    follows_made: isWeek ? 0 : 1,
    quotes_made: 0,
  };
}
