import type { ReactNode } from "react";
import { btnGhost, muted } from "../../components/ui";
import type { TodaySummary } from "../../lib/todayApi";

function Stat({ label, value, children }: { label: string; value: string; children?: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className={`text-sm ${muted}`}>{label}</dt>
      <dd className="mt-1">
        <span className="font-display text-[1.75rem] leading-tight font-semibold tracking-tight tabular-nums">{value}</span>
        {children}
      </dd>
    </div>
  );
}

function GoalStat({ label, done, goal }: { label: string; done: number; goal: number }) {
  return (
    <Stat label={label} value={String(done)}>
      {goal > 0 && (
        <>
          <span className={`text-sm ${muted}`}>{` of ${goal}`}</span>
          <progress aria-label={`${label} today`} className="goal-bar mt-2.5 block h-1 w-full" value={Math.min(done, goal)} max={goal} />
        </>
      )}
    </Stat>
  );
}

export function followerChange(change: number | null): string | null {
  if (change === null) return null;
  if (change === 0) return "same as 7 days ago";
  return `${change > 0 ? "+" : "−"}${Math.abs(change).toLocaleString("en-US")} in 7 days`;
}

export function Progress({ summary, onEditGoals }: { summary: TodaySummary; onEditGoals: () => void }) {
  const change = followerChange(summary.followers_change_7d);
  return (
    <section aria-label="Progress" className="space-y-3">
      <dl className="grid grid-cols-3 gap-8">
        <GoalStat label="Replies" done={summary.replies_today} goal={summary.reply_goal} />
        <GoalStat label="Posts" done={summary.posts_today} goal={summary.post_goal} />
        <Stat label="Followers" value={summary.followers === null ? "–" : summary.followers.toLocaleString("en-US")}>
          {change && <p className={`text-sm ${muted}`}>{change}</p>}
        </Stat>
      </dl>
      <div className="flex items-center justify-between gap-3">
        <p className={`text-sm ${muted}`}>{summary.streak_days > 1 ? `${summary.streak_days} days in a row` : ""}</p>
        <button type="button" className={btnGhost} onClick={onEditGoals}>
          Change goals
        </button>
      </div>
    </section>
  );
}
