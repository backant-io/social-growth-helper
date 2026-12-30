import { useRef, useState } from "react";
import { NotRead } from "../components/ReadFailure";
import { SaveForm } from "../components/SaveForm";
import { errorText } from "../lib/errors";
import { growthApi } from "../lib/growthApi";
import { unsaved, useSetting, type Edits } from "../lib/unsaved";
import { useLoaded } from "../lib/useLoaded";
import { p3 } from "./api";
import type { NotificationSettings, PacingConfig } from "./types";
import { danger, field, muted, panel, panelTitle } from "../components/ui";

type Limit = keyof Omit<PacingConfig, "enabled" | "min_gap_sec">;

const LIMITS: Array<[Limit, string]> = [
  ["reply", "Replies per day"],
  ["quote", "Quotes per day"],
  ["like", "Likes per day"],
  ["repost", "Reposts per day"],
  ["bookmark", "Bookmarks per day"],
  ["follow", "Follows per day"],
];
const NOTICES: Array<[keyof Omit<NotificationSettings, "enabled">, string]> = [
  ["scout_done", "Scout finished and found posts"],
  ["publish_done", "A post or a reply is on X"],
  ["publish_failed", "A post or a reply did not go out"],
  ["attention", "X needs you, for example for a login"],
  ["queue_due", "The time of a post in your queue has come"],
];

const typedLimits = unsaved<Edits<PacingConfig>>();
const typedDays = unsaved<Edits<{ days: number }>>();
const loadLimits = () => p3.pacing();
const loadUsed = () => p3.pacingUsage();
const loadNotices = async () => {
  const [desktop, growth] = await Promise.all([p3.notifications(), growthApi().settings()]);
  return { desktop, growth };
};
const loadDays = async () => ({ days: await p3.retentionDays() });
const saveDays = async ({ days }: { days: number }) => ({ days: await p3.setRetentionDays(days) });

function DailyLimits() {
  const limits = useSetting(loadLimits, typedLimits);
  const used = useLoaded(loadUsed);
  const value = limits.value;
  const usedToday = (action: Limit) => used.value?.find((use) => use.action === action)?.used_24h ?? 0;
  return (
    <section className={panel} aria-labelledby="pace-h">
      <h2 id="pace-h" className={panelTitle}>
        Daily limits
      </h2>
      <p className={`mt-1 text-sm ${muted}`}>The app stops at these numbers when the limits are on. 0 means no limit.</p>
      <div className="mt-3">
        {!value && <NotRead what="the daily limits" {...limits} rows={1} />}
        {value && (
          <SaveForm label="Save limits" isChanged={limits.isChanged} onSave={() => limits.save((next) => p3.setPacing(next))}>
            <label className="flex items-center gap-2 text-sm">
              <input type="checkbox" checked={value.enabled} onChange={(e) => limits.edit({ enabled: e.target.checked })} />
              Use daily limits
            </label>
            <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
              {LIMITS.map(([action, label]) => (
                <label key={action} className="text-sm">
                  <span className={`mb-1 block ${muted}`}>{usedToday(action) > 0 ? `${label}, ${usedToday(action)} used` : label}</span>
                  <input type="number" min={0} max={10000} className={field} value={value[action]} onChange={(e) => limits.edit({ [action]: Number(e.target.value) })} />
                </label>
              ))}
              <label className="text-sm">
                <span className={`mb-1 block ${muted}`}>Seconds between texts</span>
                <input type="number" min={0} max={3600} className={field} value={value.min_gap_sec} onChange={(e) => limits.edit({ min_gap_sec: Number(e.target.value) })} />
              </label>
            </div>
          </SaveForm>
        )}
      </div>
    </section>
  );
}

function Notifications() {
  const notices = useLoaded(loadNotices);
  const [error, setError] = useState<string | null>(null);
  const value = notices.value;
  const lastSave = useRef(Promise.resolve());
  const save = (work: () => Promise<unknown>) => {
    setError(null);
    lastSave.current = lastSave.current
      .then(work)
      .then(notices.reload)
      .catch((e: unknown) => setError(errorText(e)));
  };
  const saveDesktop = (part: Partial<NotificationSettings>) => save(async () => p3.setNotifications({ ...(await p3.notifications()), ...part }));
  const saveFirstHour = (first_hour_notifications: boolean) => save(async () => growthApi().saveSettings({ ...(await growthApi().settings()), first_hour_notifications }));
  return (
    <section className={panel} aria-labelledby="notify-h">
      <h2 id="notify-h" className={panelTitle}>
        Notifications
      </h2>
      <div className="mt-3 space-y-2 text-sm">
        {!value && <NotRead what="the notifications" {...notices} rows={1} />}
        {value && (
          <>
            <label className="flex items-center gap-2">
              <input type="checkbox" checked={value.desktop.enabled} onChange={(e) => saveDesktop({ enabled: e.target.checked })} />
              Show notifications on this computer
            </label>
            <div className="space-y-1 pl-6">
              {NOTICES.map(([kind, label]) => (
                <label key={kind} className="flex items-center gap-2">
                  <input type="checkbox" disabled={!value.desktop.enabled} checked={value.desktop[kind]} onChange={(e) => saveDesktop({ [kind]: e.target.checked })} />
                  {label}
                </label>
              ))}
              <label className="flex items-center gap-2">
                <input
                  type="checkbox"
                  disabled={!value.desktop.enabled}
                  checked={value.growth.first_hour_notifications}
                  onChange={(e) => saveFirstHour(e.target.checked)}
                />
                New replies in the first hour after your post
              </label>
            </div>
          </>
        )}
        {error && (
          <p role="alert" className={danger}>
            Not saved: {error}
          </p>
        )}
      </div>
    </section>
  );
}

function Screenshots() {
  const setting = useSetting(loadDays, typedDays);
  const { value, isChanged, edit, save } = setting;
  return (
    <section className={panel} aria-labelledby="ret-h">
      <h2 id="ret-h" className={panelTitle}>
        Screenshots
      </h2>
      <p className={`mt-1 text-sm ${muted}`}>The app makes a screenshot when it posts, and deletes it after this time.</p>
      <div className="mt-3">
        {!value && <NotRead what="the time for screenshots" {...setting} rows={1} />}
        {value && (
          <SaveForm label="Save time" isChanged={isChanged} onSave={() => save(saveDays)}>
            <label className="block max-w-40 text-sm">
              <span className={`mb-1 block ${muted}`}>Days</span>
              <input type="number" min={1} max={365} className={field} value={value.days} onChange={(e) => edit({ days: Number(e.target.value) })} />
            </label>
          </SaveForm>
        )}
      </div>
    </section>
  );
}

export function PublishSettings() {
  return (
    <>
      <DailyLimits />
      <Notifications />
      <Screenshots />
    </>
  );
}
