import type { ReactNode } from "react";
import { NotRead } from "../../components/ReadFailure";
import { SaveForm } from "../../components/SaveForm";
import { btnGhost, field, muted, sectionTitle } from "../../components/ui";
import { AUTO_DM_CONSENT_LINE, DEFAULT_AUTO_DM_SETTINGS, type AutoDmSettings } from "../../lib/autoDm";
import { autoDmApi } from "../../lib/autoDmApi";
import { creatorApi } from "../../lib/creatorApi";
import { DEFAULT_GROWTH_SETTINGS, type GrowthSettings } from "../../lib/growth";
import { growthApi } from "../../lib/growthApi";
import type { CreatorSettings, ViralThresholds } from "../../lib/types";
import { unsaved, useSetting } from "../../lib/unsaved";

const typedThresholds = unsaved<ViralThresholds>();
const typedWriting = unsaved<CreatorSettings>();
const typedGrowth = unsaved<GrowthSettings>();
const typedMessages = unsaved<AutoDmSettings>();
const loadThresholds = () => creatorApi().thresholds();
const loadWriting = () => creatorApi().settings();
const loadGrowth = () => growthApi().settings();
const loadMessages = () => autoDmApi().settings();

async function saveGrowth(next: GrowthSettings): Promise<void> {
  const { first_hour_notifications } = await growthApi().settings();
  await growthApi().saveSettings({ ...next, first_hour_notifications });
}

function Block({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="space-y-3" aria-label={title}>
      <h2 className={sectionTitle}>{title}</h2>
      {children}
    </section>
  );
}

function NumberField({ label, value, onChange, step = 1, min, max }: { label: string; value: number; onChange: (next: number) => void; step?: number; min?: number; max?: number }) {
  return (
    <label className="block text-sm">
      <span className={`mb-1 block ${muted}`}>{label}</span>
      <input type="number" step={step} min={min} max={max} className={field} value={value} onChange={(e) => onChange(Number(e.target.value))} />
    </label>
  );
}

function Check({ label, detail, checked, onChange }: { label: string; detail: string; checked: boolean; onChange: (next: boolean) => void }) {
  return (
    <label className="flex items-start gap-2.5 text-sm">
      <input type="checkbox" className="mt-0.5" checked={checked} onChange={(e) => onChange(e.target.checked)} />
      <span>
        <span className="font-medium">{label}</span>
        <span className={`block ${muted}`}>{detail}</span>
      </span>
    </label>
  );
}

function DefaultsButton({ onClick }: { onClick: () => void }) {
  return (
    <button type="button" className={btnGhost} onClick={onClick}>
      Use the defaults
    </button>
  );
}

function ViralSettings() {
  const setting = useSetting(loadThresholds, typedThresholds);
  const value = setting.value;
  const edit = (part: Partial<ViralThresholds>) => value && setting.edit({ ...value, ...part });
  return (
    <Block title="What counts as viral">
      {!value && <NotRead what="the limits for viral posts" {...setting} rows={1} />}
      {value && (
        <SaveForm label="Save thresholds" isChanged={setting.isChanged} onSave={() => setting.save((next) => creatorApi().setThresholds(next))}>
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
            <NumberField label="Minimum engagement" value={value.min_engagement} onChange={(min_engagement) => edit({ min_engagement })} />
            <NumberField label="Reach multiple" step={0.05} value={value.reach_multiple} onChange={(reach_multiple) => edit({ reach_multiple })} />
            <NumberField label="Bookmark ratio" step={0.01} value={value.bookmark_ratio} onChange={(bookmark_ratio) => edit({ bookmark_ratio })} />
            <NumberField label="Minimum bookmarks" value={value.min_bookmarks} onChange={(min_bookmarks) => edit({ min_bookmarks })} />
            <NumberField label="Assumed followers" value={value.assumed_followers} onChange={(assumed_followers) => edit({ assumed_followers })} />
          </div>
        </SaveForm>
      )}
    </Block>
  );
}

function TextSettings() {
  const setting = useSetting(loadWriting, typedWriting);
  const value = setting.value;
  const edit = (part: Partial<CreatorSettings>) => value && setting.edit({ ...value, ...part });
  return (
    <Block title="Writing">
      {!value && <NotRead what="the writing settings" {...setting} rows={1} />}
      {value && (
        <SaveForm label="Save writing settings" isChanged={setting.isChanged} onSave={() => setting.save((next) => creatorApi().saveSettings(next))}>
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <label className="block text-sm">
              <span className={`mb-1 block ${muted}`}>Originality warning at {Math.round(value.similarity_threshold * 100)}% overlap</span>
              <input
                type="range"
                aria-label="Originality warning threshold"
                className="w-full"
                min={20}
                max={95}
                step={5}
                value={Math.round(value.similarity_threshold * 100)}
                onChange={(e) => edit({ similarity_threshold: Number(e.target.value) / 100 })}
              />
              <span className={`text-xs ${muted}`}>Lower is stricter.</span>
            </label>
            <NumberField label="Character limit" value={value.max_chars} onChange={(max_chars) => edit({ max_chars })} />
            <NumberField label="Seconds between thread posts" min={0} max={3600} value={value.thread_delay_sec} onChange={(thread_delay_sec) => edit({ thread_delay_sec })} />
          </div>
        </SaveForm>
      )}
    </Block>
  );
}

function ProfileSettings() {
  const setting = useSetting(loadGrowth, typedGrowth);
  const value = setting.value;
  const edit = (part: Partial<GrowthSettings>) => value && setting.edit({ ...value, ...part });
  return (
    <Block title="Profiles">
      {!value && <NotRead what="the settings for profiles" {...setting} rows={1} />}
      {value && (
        <SaveForm label="Save growth limits" isChanged={setting.isChanged} onSave={() => setting.save(saveGrowth)} actions={<DefaultsButton onClick={() => edit(DEFAULT_GROWTH_SETTINGS)} />}>
          <Check label="Show Follow on suggested profiles" detail="One click follows one account. Never automatic." checked={value.follow_enabled} onChange={(follow_enabled) => edit({ follow_enabled })} />
          <Check
            label="Check suggested profiles in the background"
            detail="About 5 profiles a day, inside the Analytics reading budget."
            checked={value.background_lookups}
            onChange={(background_lookups) => edit({ background_lookups })}
          />
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
            <NumberField label="Follows per day" min={1} max={40} value={value.follow_daily_cap} onChange={(follow_daily_cap) => edit({ follow_daily_cap })} />
            <NumberField label="Seconds between follows" min={30} max={3600} value={value.follow_gap_secs} onChange={(follow_gap_secs) => edit({ follow_gap_secs })} />
            <NumberField label="Profiles to watch" min={5} max={50} value={value.watchlist_cap} onChange={(watchlist_cap) => edit({ watchlist_cap })} />
          </div>
        </SaveForm>
      )}
    </Block>
  );
}

function MessageSettings() {
  const setting = useSetting(loadMessages, typedMessages);
  const value = setting.value;
  const edit = (part: Partial<AutoDmSettings>) => value && setting.edit({ ...value, ...part });
  return (
    <Block title="Messages">
      <p className={`text-sm ${muted}`}>{AUTO_DM_CONSENT_LINE}</p>
      {!value && <NotRead what="the settings for messages" {...setting} rows={1} />}
      {value && (
        <SaveForm label="Save messages" isChanged={setting.isChanged} onSave={() => setting.save((next) => autoDmApi().saveSettings(next))} actions={<DefaultsButton onClick={() => edit(DEFAULT_AUTO_DM_SETTINGS)} />}>
          <Check label="Draft messages in the Inbox" detail="Each message waits for your click." checked={value.enabled} onChange={(enabled) => edit({ enabled })} />
          <NumberField label="Messages per day" min={1} max={20} value={value.daily_cap} onChange={(daily_cap) => edit({ daily_cap })} />
        </SaveForm>
      )}
    </Block>
  );
}

export function WritingSettings() {
  return (
    <div className="space-y-8">
      <ViralSettings />
      <TextSettings />
      <ProfileSettings />
      <MessageSettings />
    </div>
  );
}
