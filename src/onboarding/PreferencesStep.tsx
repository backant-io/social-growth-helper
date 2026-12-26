import { useState } from "react";
import { NotRead } from "../components/ReadFailure";
import { SaveForm } from "../components/SaveForm";
import { btnGhost, btnPrimary, danger, field, muted, panel, panelTitle } from "../components/ui";
import { api } from "../lib/api";
import { errorText } from "../lib/errors";
import { joinList, parseList, stripHandle } from "../lib/lists";
import type { Preferences } from "../lib/types";
import { unsaved, useSetting, type Edits } from "../lib/unsaved";

type ListName = keyof Preferences;

const FIELDS: Array<{ id: ListName; label: string; example: string }> = [
  { id: "niche_topics", label: "Niche topics", example: "indie hacking, rust, local-first software" },
  { id: "prefer_accounts", label: "Accounts to prefer", example: "@handle, @another" },
  { id: "avoid_accounts", label: "Accounts to avoid", example: "@handle" },
  { id: "languages", label: "Languages", example: "en, de" },
];

const typedPreferences = unsaved<Edits<Preferences>>();

const withLanguage = (stored: Preferences): Preferences => ({ ...stored, languages: stored.languages.length ? stored.languages : ["en"] });
const loadPreferences = async () => withLanguage(await api.getPreferences());

async function savePreferences(next: Preferences): Promise<Preferences> {
  return withLanguage(await api.savePreferences({ ...next, prefer_accounts: next.prefer_accounts.map(stripHandle), avoid_accounts: next.avoid_accounts.map(stripHandle) }));
}

function ListField({ label, example, items, onChange, hasFocus }: { label: string; example: string; items: string[]; onChange: (next: string[]) => void; hasFocus: boolean }) {
  const [typed, setTyped] = useState("");
  const list = joinList(items);
  return (
    <label className="block text-sm font-medium">
      {label}
      <input
        aria-label={label}
        autoFocus={hasFocus}
        className={`${field} mt-1 py-2`}
        value={joinList(parseList(typed)) === list ? typed : list}
        onChange={(e) => {
          setTyped(e.target.value);
          onChange(parseList(e.target.value));
        }}
        placeholder={example}
      />
    </label>
  );
}

function Fields({ value, onChange, hasFocus }: { value: Preferences; onChange: (part: Partial<Preferences>) => void; hasFocus: boolean }) {
  return FIELDS.map(({ id, label, example }, index) => (
    <ListField key={id} label={label} example={example} hasFocus={hasFocus && index === 0} items={value[id]} onChange={(next) => onChange({ [id]: next })} />
  ));
}

export function PreferencesStep({ onSaved, onBack }: { onSaved: () => void; onBack: () => void }) {
  const preferences = useSetting(loadPreferences, typedPreferences);
  const [isBusy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      await preferences.save(savePreferences);
      onSaved();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form
      className="flex h-full flex-col"
      onSubmit={(e) => {
        e.preventDefault();
        if (preferences.value && !isBusy) void save();
      }}
    >
      <div className="-mx-1 flex-1 space-y-4 overflow-y-auto p-1">
        <p className={`text-sm ${muted}`}>Scout looks for posts in these topics. You can change them later in Settings.</p>
        {preferences.value ? <Fields value={preferences.value} onChange={preferences.edit} hasFocus /> : <NotRead what="your topics" {...preferences} />}
        {error && (
          <p role="alert" className={`text-sm ${danger}`}>
            {error}
          </p>
        )}
      </div>
      <div className="mt-4 flex justify-between border-t border-zinc-200 pt-4 dark:border-zinc-800">
        <button type="button" onClick={onBack} className={btnGhost}>
          Back
        </button>
        <button type="submit" disabled={isBusy || !preferences.value} className={btnPrimary}>
          Save and continue
        </button>
      </div>
    </form>
  );
}

export function PreferencesPanel() {
  const preferences = useSetting(loadPreferences, typedPreferences);
  return (
    <section className={panel} aria-labelledby="prefs-h">
      <h2 id="prefs-h" className={panelTitle}>
        Scout preferences
      </h2>
      <div className="mt-3">
        {preferences.value ? (
          <SaveForm label="Save preferences" isMain isChanged={preferences.isChanged} onSave={() => preferences.save(savePreferences)}>
            <Fields value={preferences.value} onChange={preferences.edit} hasFocus={false} />
          </SaveForm>
        ) : (
          <NotRead what="your preferences" {...preferences} />
        )}
      </div>
    </section>
  );
}
