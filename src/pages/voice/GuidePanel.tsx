import { useState } from "react";
import { btn, btnPrimary, danger, Disclosure, field, list, LoadingBlock, muted, Notice } from "../../components/ui";
import { DiffView } from "../../learning/DiffView";
import { api } from "../../lib/api";
import { errorText } from "../../lib/errors";
import { previousVersion, styleVersionDiff } from "../../lib/styleDiff";
import type { EmojiPolicy, HashtagPolicy, StyleGuide } from "../../lib/types";
import { useLoaded } from "../../lib/useLoaded";
import { TryVoice } from "./TryVoice";
import { WordList } from "./WordList";

const EMOJI: Array<{ value: EmojiPolicy; label: string }> = [
  { value: "none", label: "No emoji" },
  { value: "minimal", label: "Max 1 emoji" },
  { value: "allowed", label: "Allowed" },
];
const HASHTAGS: Array<{ value: HashtagPolicy; label: string }> = [
  { value: "none", label: "No hashtags" },
  { value: "max_1", label: "Max 1 hashtag" },
  { value: "allowed", label: "Allowed" },
];

const loadGuide = async () => {
  const [active, versions] = await Promise.all([api.styleGetActiveGuide(), api.styleListGuideVersions()]);
  return { active, versions };
};

function Choice<T extends string>({ label, options, value, onChange }: { label: string; options: Array<{ value: T; label: string }>; value: T; onChange: (value: T) => void }) {
  return (
    <label className="text-sm">
      <span className={`mb-1 block ${muted}`}>{label}</span>
      <select
        className={field}
        value={value}
        onChange={(e) => {
          const next = options.find((option) => option.value === e.target.value);
          if (next) onChange(next.value);
        }}
      >
        {options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </select>
    </label>
  );
}

function GuideForm({ guide, onSaved }: { guide: StyleGuide; onSaved: (note: string) => Promise<void> }) {
  const [form, setForm] = useState(guide);
  const [isSaving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const change = (patch: Partial<StyleGuide>) => setForm((old) => ({ ...old, ...patch }));
  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      const { free_text_guide, learned_rules, banned_patterns, max_reply_chars, emoji_policy, hashtag_policy } = form;
      const saved = await api.styleSaveGuideVersion({ free_text_guide, learned_rules, banned_patterns, max_reply_chars, emoji_policy, hashtag_policy, note: null });
      await onSaved(`Saved as version ${saved.version}.`);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setSaving(false);
    }
  };
  return (
    <form
      className="space-y-6"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <label className="block text-sm font-medium">
        How you write
        <textarea rows={5} className={`${field} mt-1.5 text-[15px] leading-relaxed font-normal`} value={form.free_text_guide} onChange={(e) => change({ free_text_guide: e.target.value })} placeholder="Short sentences. One concrete detail. A dry joke is fine." />
      </label>
      <WordList label="Never write" words={form.banned_patterns} placeholder="game changer" onChange={(banned_patterns) => change({ banned_patterns })} />
      <WordList label="Always do" words={form.learned_rules} placeholder="Start with one number" onChange={(learned_rules) => change({ learned_rules })} />
      <div className="grid gap-4 sm:grid-cols-3">
        <label className="text-sm">
          <span className={`mb-1 block ${muted}`}>Longest reply</span>
          <input type="number" min={40} max={2000} className={field} value={form.max_reply_chars} onChange={(e) => change({ max_reply_chars: e.target.valueAsNumber || guide.max_reply_chars })} />
        </label>
        <Choice label="Emoji" options={EMOJI} value={form.emoji_policy} onChange={(emoji_policy) => change({ emoji_policy })} />
        <Choice label="Hashtags" options={HASHTAGS} value={form.hashtag_policy} onChange={(hashtag_policy) => change({ hashtag_policy })} />
      </div>
      {error && (
        <p role="alert" className={`text-sm ${danger}`}>
          {error}
        </p>
      )}
      <button type="submit" className={btnPrimary} disabled={isSaving || !form.free_text_guide.trim()}>
        {isSaving ? "Saving…" : "Save"}
      </button>
    </form>
  );
}

function VersionRow({ version, versions, onUse }: { version: StyleGuide; versions: StyleGuide[]; onUse: () => void }) {
  const [isOpen, setOpen] = useState(false);
  return (
    <li className="space-y-3 py-3">
      <div className="flex items-center justify-between gap-3 text-sm">
        <span>
          Version {version.version}
          <span className={`ml-2 ${muted}`}>{[version.is_active ? "In use" : null, version.note].filter(Boolean).join(" · ")}</span>
        </span>
        <span className="flex gap-2">
          <button type="button" className={btn} aria-expanded={isOpen} onClick={() => setOpen((open) => !open)}>
            {isOpen ? "Hide changes" : "Show changes"}
          </button>
          {!version.is_active && (
            <button type="button" className={btn} onClick={onUse}>
              Use this version
            </button>
          )}
        </span>
      </div>
      {isOpen && <DiffView diff={styleVersionDiff(previousVersion(versions, version.version), version)} label={`Changes in version ${version.version}`} />}
    </li>
  );
}

export function GuidePanel({ onConnect }: { onConnect: () => void }) {
  const guide = useLoaded(loadGuide);
  const [note, setNote] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  if (!guide.value) return guide.error ? <Notice tone="error">{guide.error}</Notice> : <LoadingBlock label="Loading your voice" />;
  const { active, versions } = guide.value;
  const saved = async (text: string) => {
    await guide.reload();
    setNote(text);
  };
  const activate = (version: number) =>
    void api
      .styleActivateGuideVersion(version)
      .then(() => saved(`Version ${version} is in use.`))
      .catch((e) => setError(errorText(e)));

  return (
    <div role="tabpanel" aria-label="Your voice" className="space-y-8">
      {error && <Notice tone="error">{error}</Notice>}
      <GuideForm key={active.id} guide={active} onSaved={saved} />
      {note && (
        <p role="status" className="text-sm">
          {note}
        </p>
      )}
      <Disclosure summary="Try it on a post">
        <TryVoice onConnect={onConnect} />
      </Disclosure>
      {versions.length > 0 && (
        <Disclosure summary="Versions">
          <ul className={list}>
            {versions.map((version) => (
              <VersionRow key={version.id} version={version} versions={versions} onUse={() => activate(version.version)} />
            ))}
          </ul>
        </Disclosure>
      )}
    </div>
  );
}
