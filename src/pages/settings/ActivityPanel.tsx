import { EmptyBlock, list, LoadingBlock, muted, Notice } from "../../components/ui";
import { useLoaded } from "../../lib/useLoaded";
import { p3 } from "../../phase3/api";
import type { ActivityEntry } from "../../phase3/types";

const EVENTS = ["publish:update", "scout:finished", "scout:error", "browser:halt"];
const loadActivity = () => p3.activity(200);

const KIND_LABEL: Record<ActivityEntry["kind"], string> = { scout: "Scout", publish: "Post", action: "Action", challenge: "Needs you", error: "Error" };

function dotColor({ ok, kind }: ActivityEntry): string {
  if (kind === "challenge") return "bg-amber-500";
  return ok === false || kind === "error" ? "bg-red-600" : "bg-zinc-400";
}

export function ActivityPanel() {
  const activity = useLoaded(loadActivity, EVENTS);
  if (activity.error) return <Notice tone="error">{activity.error}</Notice>;
  if (!activity.value) return <LoadingBlock label="Loading activity" />;
  if (activity.value.length === 0) return <EmptyBlock title="Nothing yet">What the app does on X shows up here.</EmptyBlock>;
  return (
    <ul role="tabpanel" aria-label="Activity" className={list}>
      {activity.value.map((entry) => (
        <li key={entry.id} className="flex items-start justify-between gap-4 py-3.5 text-sm">
          <div className="min-w-0">
            <p className="flex items-center gap-2">
              <span aria-hidden="true" className={`h-1.5 w-1.5 shrink-0 rounded-full ${dotColor(entry)}`} />
              <span className="font-medium">{entry.title}</span>
              <span className={`text-xs ${muted}`}>{KIND_LABEL[entry.kind]}</span>
            </p>
            {entry.detail && <p className={`mt-1 ${muted}`}>{entry.detail}</p>}
            {entry.screenshot && <p className={`mt-1 text-xs break-all ${muted}`}>{entry.screenshot}</p>}
          </div>
          <time className={`shrink-0 text-xs tabular-nums ${muted}`} dateTime={entry.at}>
            {new Date(entry.at).toLocaleString("en-US", { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" })}
          </time>
        </li>
      ))}
    </ul>
  );
}
