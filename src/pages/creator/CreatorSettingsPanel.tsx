import { useEffect, useState } from "react";
import { btn, field, muted, Notice, sectionTitle } from "../../components/ui";
import { AUTO_DM_CONSENT_LINE, DEFAULT_AUTO_DM_SETTINGS, type AutoDmSettings } from "../../lib/autoDm";
import { autoDmApi } from "../../lib/autoDmApi";
import { creatorApi } from "../../lib/creatorApi";
import { DEFAULT_GROWTH_SETTINGS, type GrowthSettings } from "../../lib/growth";
import { growthApi } from "../../lib/growthApi";
import type { CreatorSettings, ViralThresholds } from "../../lib/types";

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

function useGrowthSettings() {
  const [s, setS] = useState<GrowthSettings | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    growthApi()
      .settings()
      .then(setS)
      .catch((e) => setError(message(e)));
  }, []);
  const save = async (next: GrowthSettings) => {
    setError(null);
    try {
      setS(await growthApi().saveSettings(next));
      return true;
    } catch (e) {
      setError(message(e));
      return false;
    }
  };
  return { s, setS, save, error };
}

/** Settings → General: off by default; one batched notification when replies arrive under a fresh post. */
export function FirstHourNotifications() {
  const { s, save, error } = useGrowthSettings();
  if (!s) return null;
  return (
    <section className="space-y-2" aria-labelledby="fh-n">
      <label className="flex items-start gap-2.5 text-sm">
        <input type="checkbox" className="mt-0.5" checked={s.first_hour_notifications} onChange={(e) => void save({ ...s, first_hour_notifications: e.target.checked })} />
        <span>
          <span id="fh-n" className="font-medium">
            Notify me about replies in the first hour
          </span>
          <span className={`block ${muted}`}>One quiet notification when new replies arrive under a post you just published.</span>
        </span>
      </label>
      {error && <Notice tone="error">{error}</Notice>}
    </section>
  );
}

function useAutoDmSettings() {
  const [s, setS] = useState<AutoDmSettings | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    autoDmApi()
      .settings()
      .then(setS)
      .catch((e) => setError(message(e)));
  }, []);
  const save = async (next: AutoDmSettings) => {
    setError(null);
    try {
      setS(await autoDmApi().saveSettings(next));
      return true;
    } catch (e) {
      setError(message(e));
      return false;
    }
  };
  return { s, setS, save, error };
}

/** Settings → Advanced → Creator & Virality: what counts as viral, writing limits, and Growth hacking limits. */
export function CreatorSettingsPanel() {
  const api = creatorApi();
  const growth = useGrowthSettings();
  const autoDm = useAutoDmSettings();
  const [thresholds, setThresholds] = useState<ViralThresholds | null>(null);
  const [settings, setSettings] = useState<CreatorSettings | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    Promise.all([api.thresholds(), api.settings()])
      .then(([t, s]) => {
        setThresholds(t);
        setSettings(s);
      })
      .catch((e) => setError(message(e)));
  }, [api]);

  const run = async (fn: () => Promise<void>) => {
    setError(null);
    setNotice(null);
    try {
      await fn();
      setNotice("Saved.");
    } catch (e) {
      setError(message(e));
    }
  };

  const num = (label: string, value: number, apply: (n: number) => void, opts: { step?: number; min?: number; max?: number } = {}) => (
    <label className="block text-sm">
      <span className={`mb-1 block ${muted}`}>{label}</span>
      <input type="number" step={opts.step ?? 1} min={opts.min} max={opts.max} className={field} value={value} onChange={(e) => apply(Number(e.target.value))} />
    </label>
  );

  const g = growth.s;
  const dm = autoDm.s;
  return (
    <div className="space-y-8">
      {(error || growth.error || autoDm.error) && <Notice tone="error">{error ?? growth.error ?? autoDm.error}</Notice>}
      {notice && <p className={`text-sm ${muted}`}>{notice}</p>}

      {thresholds && (
        <section className="space-y-3" aria-labelledby="th-h">
          <h2 id="th-h" className={sectionTitle}>
            What counts as viral
          </h2>
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
            {num("Minimum engagement", thresholds.min_engagement, (n) => setThresholds({ ...thresholds, min_engagement: n }))}
            {num("Reach multiple", thresholds.reach_multiple, (n) => setThresholds({ ...thresholds, reach_multiple: n }), { step: 0.05 })}
            {num("Bookmark ratio", thresholds.bookmark_ratio, (n) => setThresholds({ ...thresholds, bookmark_ratio: n }), { step: 0.01 })}
            {num("Minimum bookmarks", thresholds.min_bookmarks, (n) => setThresholds({ ...thresholds, min_bookmarks: n }))}
            {num("Assumed followers", thresholds.assumed_followers, (n) => setThresholds({ ...thresholds, assumed_followers: n }))}
          </div>
          <button type="button" className={btn} onClick={() => void run(async () => setThresholds(await api.setThresholds(thresholds)))}>
            Save thresholds
          </button>
        </section>
      )}

      {settings && (
        <section className="space-y-3" aria-labelledby="cs-h">
          <h2 id="cs-h" className={sectionTitle}>
            Writing
          </h2>
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <label className="block text-sm">
              <span className={`mb-1 block ${muted}`}>Originality warning at {Math.round(settings.similarity_threshold * 100)}% overlap</span>
              <input type="range" aria-label="Originality warning threshold" className="w-full" min={20} max={95} step={5} value={Math.round(settings.similarity_threshold * 100)} onChange={(e) => setSettings({ ...settings, similarity_threshold: Number(e.target.value) / 100 })} />
              <span className={`text-xs ${muted}`}>Lower is stricter.</span>
            </label>
            {num("Character limit", settings.max_chars, (n) => setSettings({ ...settings, max_chars: n }))}
            {num("Seconds between thread posts", settings.thread_delay_sec, (n) => setSettings({ ...settings, thread_delay_sec: n }), { min: 0, max: 3600 })}
          </div>
          <p className={`text-xs ${muted}`}>Thread gap spaces later parts when you queue a thread from Compose. Each part still needs Post confirm.</p>
          <button type="button" className={btn} onClick={() => void run(async () => setSettings(await api.saveSettings(settings)))}>
            Save writing settings
          </button>
        </section>
      )}

      {g && (
        <section className="space-y-3" aria-labelledby="gh-h">
          <h2 id="gh-h" className={sectionTitle}>
            Growth hacking
          </h2>
          <label className="flex items-start gap-2.5 text-sm">
            <input type="checkbox" className="mt-0.5" checked={g.follow_enabled} onChange={(e) => growth.setS({ ...g, follow_enabled: e.target.checked })} />
            <span>
              <span className="font-medium">Show Follow on suggested profiles</span>
              <span className={`block ${muted}`}>One click follows one account. Never automatic.</span>
            </span>
          </label>
          <label className="flex items-start gap-2.5 text-sm">
            <input type="checkbox" className="mt-0.5" checked={g.background_lookups} onChange={(e) => growth.setS({ ...g, background_lookups: e.target.checked })} />
            <span>
              <span className="font-medium">Check suggested profiles in the background</span>
              <span className={`block ${muted}`}>About 5 profiles a day, inside the Analytics reading budget.</span>
            </span>
          </label>
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
            {num("Follows per day", g.follow_daily_cap, (n) => growth.setS({ ...g, follow_daily_cap: n }), { min: 1, max: 40 })}
            {num("Seconds between follows", g.follow_gap_secs, (n) => growth.setS({ ...g, follow_gap_secs: n }), { min: 30, max: 3600 })}
            {num("Profiles to watch", g.watchlist_cap, (n) => growth.setS({ ...g, watchlist_cap: n }), { min: 5, max: 50 })}
          </div>
          <div className="flex items-center gap-2">
            <button type="button" className={btn} onClick={() => void growth.save(g).then((ok) => ok && setNotice("Saved."))}>
              Save growth limits
            </button>
            <button type="button" className={`text-sm underline ${muted}`} onClick={() => growth.setS({ ...DEFAULT_GROWTH_SETTINGS, first_hour_notifications: g.first_hour_notifications })}>
              Reset to defaults
            </button>
          </div>

          {dm && (
            <div className="space-y-3 border-t border-zinc-200 pt-4 dark:border-zinc-800">
              <h3 className="text-sm font-medium">Auto DM</h3>
              <p className={`text-sm ${muted}`}>{AUTO_DM_CONSENT_LINE}</p>
              <label className="flex items-start gap-2.5 text-sm">
                <input type="checkbox" className="mt-0.5" checked={dm.enabled} onChange={(e) => autoDm.setS({ ...dm, enabled: e.target.checked })} />
                <span>
                  <span className="font-medium">Draft DMs into a review queue</span>
                  <span className={`block ${muted}`}>Off by default. Nothing sends until you confirm each one.</span>
                </span>
              </label>
              {num("DMs confirmed per day", dm.daily_cap, (n) => autoDm.setS({ ...dm, daily_cap: n }), { min: 1, max: 20 })}
              <div className="flex items-center gap-2">
                <button type="button" className={btn} onClick={() => void autoDm.save(dm).then((ok) => ok && setNotice("Saved."))}>
                  Save Auto DM
                </button>
                <button type="button" className={`text-sm underline ${muted}`} onClick={() => autoDm.setS({ ...DEFAULT_AUTO_DM_SETTINGS })}>
                  Reset Auto DM
                </button>
              </div>
            </div>
          )}
        </section>
      )}
    </div>
  );
}
