import { useState } from "react";
import { btn, input, muted } from "../../components/ui";

interface Props {
  label: string;
  words: string[];
  placeholder: string;
  onChange: (words: string[]) => void;
}

export function WordList({ label, words, placeholder, onChange }: Props) {
  const [typed, setTyped] = useState("");
  const add = () => {
    const word = typed.trim();
    if (!word) return;
    if (!words.some((other) => other.toLowerCase() === word.toLowerCase())) onChange([...words, word]);
    setTyped("");
  };
  return (
    <div className="space-y-2">
      <label className="block text-sm font-medium">
        {label}
        <span className="mt-1.5 flex gap-2 font-normal">
          <input
            className={`${input} flex-1`}
            placeholder={placeholder}
            value={typed}
            onChange={(e) => setTyped(e.target.value)}
            onKeyDown={(e) => {
              if (e.key !== "Enter") return;
              e.preventDefault();
              add();
            }}
          />
          <button type="button" className={btn} disabled={!typed.trim()} onClick={add}>
            Add
          </button>
        </span>
      </label>
      {words.length > 0 && (
        <ul className="flex flex-wrap gap-1.5">
          {words.map((word) => (
            <li key={word} className="flex items-center gap-1 rounded-full border border-zinc-300 py-0.5 pr-1 pl-3 text-sm dark:border-zinc-700">
              {word}
              <button type="button" aria-label={`Remove ${word}`} className={`rounded-full px-1.5 ${muted} hover:text-zinc-950 dark:hover:text-zinc-50`} onClick={() => onChange(words.filter((other) => other !== word))}>
                ×
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
