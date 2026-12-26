import { useState } from "react";
import { NotRead } from "../components/ReadFailure";
import { SaveForm } from "../components/SaveForm";
import { btnGhost, btnPrimary, danger, field, muted, panel, panelTitle } from "../components/ui";
import { api } from "../lib/api";
import { errorText } from "../lib/errors";
import { joinList, parseList, stripHandle } from "../lib/lists";
import { unsaved, useSetting } from "../lib/unsaved";

interface Typed {
  topics: string;
  prefer: string;
  avoid: string;
  languages: string;
}

const FIELDS: Array<{ id: keyof Typed; label: string; example: string }> = [
  { id: "topics", label: "Niche topics", example: "indie hacking, rust, local-first software" },
  { id: "prefer", label: "Accounts to prefer", example: "@handle, @another" },
  { id: "avoid", label: "Accounts to avoid", example: "@handle" },
  { id: "languages", label: "Languages", example: "en, de" },
];

const typedPreferences = unsaved<Typed>();

async function loadPreferences(): Promise<Typed> {
  const { niche_topics, prefer_accounts, avoid_accounts, languages } = await api.getPreferences();
  return { topics: joinList(niche_topics), prefer: joinList(prefer_accounts), avoid: joinList(avoid_accounts), languages: joinList(languages.length ? languages : ["en"]) };
}

const savePreferences = ({ topics, prefer, avoid, languages }: Typed) =>
  api.savePreferences({
    niche_topics: parseList(topics),
    prefer_accounts: parseList(prefer).map(stripHandle),
    avoid_accounts: parseList(avoid).map(stripHandle),
    languages: parseList(languages),
  });

function Fields({ value, onChange, hasFocus }: { value: Typed; onChange: (next: Typed) => void; hasFocus: boolean }) {
  return FIELDS.map(({ id, label, example }, index) => (
    <label key={id} className="block text-sm font-medium">
      {label}
      <input aria-label={label} autoFocus={hasFocus && index === 0} className={`${field} mt-1 py-2`} value={value[id]} onChange={(e) => onChange({ ...value, [id]: e.target.value })} placeholder={example} />
    </label>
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
