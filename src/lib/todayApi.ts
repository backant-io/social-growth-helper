import { p3 } from "../phase3/api";
import type { DraftView, QueueItem } from "../phase3/types";
import { inTauri } from "./api";

export interface TodaySummary {
  replies_today: number;
  reply_goal: number;
  posts_today: number;
  post_goal: number;
  streak_days: number;
  followers: number | null;
  followers_change_7d: number | null;
}

export interface FollowUp {
  post_id: string;
  post_text: string;
  draft_id: string;
  text: string;
}

export interface TodayApi {
  summary(): Promise<TodaySummary>;
  setGoals(replyGoal: number, postGoal: number): Promise<TodaySummary>;
  followUp(): Promise<FollowUp | null>;
  openFollowUp(followUp: FollowUp, item: QueueItem): Promise<DraftView>;
  skipFollowUp(followUp: FollowUp): Promise<void>;
}

async function call<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

const timeZone = () => ({ tzOffsetMinutes: new Date().getTimezoneOffset() });

const tauriToday: TodayApi = {
  summary: () => call("today_summary", timeZone()),
  setGoals: (replyGoal, postGoal) => call("today_set_goals", { replyGoal, postGoal, ...timeZone() }),
  followUp: () => call("growth_follow_up", {}),
  openFollowUp: (followUp) => p3.draftGet(followUp.draft_id),
  skipFollowUp: (followUp) => p3.draftDiscard(followUp.draft_id, null),
};

export function createMockToday(): TodayApi {
  let summary: TodaySummary = { replies_today: 4, reply_goal: 10, posts_today: 0, post_goal: 1, streak_days: 3, followers: 1284, followers_change_7d: 26 };
  let isSkipped = false;
  return {
    summary: async () => summary,
    setGoals: async (replyGoal, postGoal) => (summary = { ...summary, reply_goal: replyGoal, post_goal: postGoal }),
    followUp: async () => (isSkipped ? null : { post_id: "1800", post_text: "Shipping one small improvement every Friday compounds faster and tells you what users care about.", draft_id: "follow-1800", text: "I wrote the full list down. It is on the first link of my profile." }),
    openFollowUp: async (_followUp, item) => p3.previewDraft(item, () => undefined),
    skipFollowUp: async () => {
      isSkipped = true;
    },
  };
}

const preview = createMockToday();

export function todayApi(): TodayApi {
  return inTauri() ? tauriToday : preview;
}
