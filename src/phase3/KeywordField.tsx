import { useState } from "react";
import { addKeywords } from "./logic";
import { muted } from "./ui";

interface Props {
  keywords: string[];
  onChange: (next: string[]) => void;
  /** Shown when the user edited the list away from their saved niches. */
  onReset?: () => void;
  onSubmit?: () => void;
}

/** Removable keyword chips with an inline add field, for one Scout session. */
export function KeywordField({ keywords, onChange, onReset, onSubmit }: Props) {
  const [draft, setDraft] = useState("");

  const commit = () => {
    if (!draft.trim()) return false;
    onChange(addKeywords(keywords, draft));
    setDraft("");
    return true;
  };

  return (
    <div>
      <div className="mb-1.5 flex items-baseline justify-between">
        <span className={`text-sm ${muted}`}>Keywords</span>
        {onReset && (
          <button type="button" data-testid="keywords-reset" className={`text-xs ${muted} hover:text-zinc-950 dark:hover:text-zinc-100`} onClick={onReset}>
            Reset to niches
          </button>
        )}
      </div>
      <div className="flex flex-wrap items-center gap-1.5 rounded-lg border border-zinc-300 px-2 py-1.5 focus-within:border-zinc-900 dark:border-zinc-700 dark:focus-within:border-zinc-300" data-testid="scout-keywords">
        {keywords.map((k) => (
          <span key={k.toLowerCase()} className="inline-flex items-center gap-1 rounded-full border border-zinc-300 py-0.5 pl-2.5 pr-1 text-sm dark:border-zinc-700">
            {k}
            <button type="button" aria-label={`Remove ${k}`} className={`rounded-full px-1 leading-none ${muted} hover:text-zinc-950 dark:hover:text-zinc-100`} onClick={() => onChange(keywords.filter((x) => x !== k))}>
              ×
            </button>
          </span>
        ))}
        <input
          aria-label="Add keyword"
          value={draft}
          placeholder={keywords.length ? "Add keyword…" : "e.g. rust, local-first software"}
          onChange={(e) => {
            const v = e.target.value;
            if (v.includes(",")) {
              onChange(addKeywords(keywords, v));
              setDraft("");
            } else setDraft(v);
          }}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              if (!commit()) onSubmit?.();
            } else if (e.key === "Backspace" && !draft && keywords.length) {
              onChange(keywords.slice(0, -1));
            }
          }}
          className="min-w-[8rem] flex-1 bg-transparent px-1 py-0.5 text-sm outline-none placeholder:text-zinc-400"
        />
      </div>
      {keywords.length === 0 && <p className={`mt-1.5 text-xs ${muted}`}>Set default niches any time in Settings → General.</p>}
    </div>
  );
}
