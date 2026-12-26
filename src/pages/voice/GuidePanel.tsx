import { useState } from "react";
import { NotRead, ReadFailure } from "../../components/ReadFailure";
import { SaveForm } from "../../components/SaveForm";
import { btn, Disclosure, field, list, muted, Notice } from "../../components/ui";
import { DiffView } from "../../learning/DiffView";
import { api } from "../../lib/api";
import { errorText } from "../../lib/errors";
import { previousVersion, styleVersionDiff } from "../../lib/styleDiff";
import type { EmojiPolicy, HashtagPolicy, StyleGuide } from "../../lib/types";
import { useLoaded } from "../../lib/useLoaded";
import { TryVoice } from "./TryVoice";
import { useGuideForm } from "./useGuideForm";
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

function GuideForm({ guide, onSaved }: { guide: StyleGuide; onSaved: () => Promise<void> }) {
  const { form, bannedWord, learnedWord, isChanged, change, save } = useGuideForm(guide, null);
  return (
    <SaveForm label="Save" isMain isChanged={isChanged} canSave={form.free_text_guide.trim() !== ""} onSave={async () => `Saved as version ${(await save(onSaved)).version}.`}>
      <label className="block text-sm font-medium">
        How you write
        <textarea rows={5} className={`${field} mt-1.5 text-[15px] leading-relaxed font-normal`} value={form.free_text_guide} onChange={(e) => change({ free_text_guide: e.target.value })} placeholder="Short sentences. One concrete detail. A dry joke is fine." />
      </label>
      <WordList
        label="Never write"
        words={form.banned_patterns}
        typed={bannedWord}
        placeholder="game changer"
        onType={(typed) => change({}, { bannedWord: typed })}
        onWords={(banned_patterns, typed) => change({ banned_patterns }, { bannedWord: typed })}
      />
      <WordList
        label="Always do"
        words={form.learned_rules}
        typed={learnedWord}
        placeholder="Start with one number"
        onType={(typed) => change({}, { learnedWord: typed })}
        onWords={(learned_rules, typed) => change({ learned_rules }, { learnedWord: typed })}
      />
      <div className="grid gap-4 sm:grid-cols-3">
        <label className="text-sm">
          <span className={`mb-1 block ${muted}`}>Longest reply</span>
          <input type="number" min={40} max={2000} className={field} value={form.max_reply_chars} onChange={(e) => change({ max_reply_chars: e.target.valueAsNumber || guide.max_reply_chars })} />
        </label>
        <Choice label="Emoji" options={EMOJI} value={form.emoji_policy} onChange={(emoji_policy) => change({ emoji_policy })} />
        <Choice label="Hashtags" options={HASHTAGS} value={form.hashtag_policy} onChange={(hashtag_policy) => change({ hashtag_policy })} />
      </div>
    </SaveForm>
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

function Versions({ versions, onChanged }: { versions: StyleGuide[]; onChanged: () => Promise<void> }) {
  const [note, setNote] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const activate = async (version: number) => {
    setNote(null);
    setError(null);
    try {
      await api.styleActivateGuideVersion(version);
      await onChanged();
      setNote(`Version ${version} is in use.`);
    } catch (e) {
      setError(errorText(e));
    }
  };
  return (
    <Disclosure summary="Versions">
      {error && <Notice tone="error">{error}</Notice>}
      {note && (
        <p role="status" className="text-sm">
          {note}
        </p>
      )}
      <ul className={list}>
        {versions.map((version) => (
          <VersionRow key={version.id} version={version} versions={versions} onUse={() => void activate(version.version)} />
        ))}
      </ul>
    </Disclosure>
  );
}

export function GuidePanel({ onConnect }: { onConnect: () => void }) {
  const guide = useLoaded(loadGuide);
  if (!guide.value) return <NotRead what="your voice" {...guide} />;
  const { active, versions } = guide.value;
  return (
    <div role="tabpanel" aria-label="Your voice" className="space-y-8">
      {guide.error && <ReadFailure what="your voice" error={guide.error} reload={guide.reload} />}
      <GuideForm guide={active} onSaved={guide.reload} />
      <Disclosure summary="Try it on a post">
        <TryVoice onConnect={onConnect} />
      </Disclosure>
      {versions.length > 0 && <Versions versions={versions} onChanged={guide.reload} />}
    </div>
  );
}
