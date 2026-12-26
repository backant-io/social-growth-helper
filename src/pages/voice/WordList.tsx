import { btn, input, muted } from "../../components/ui";
import { withWord } from "./useGuideForm";

interface Props {
  label: string;
  words: string[];
  typed: string;
  placeholder: string;
  onType: (typed: string) => void;
  onWords: (words: string[], typed: string) => void;
}

export function WordList({ label, words, typed, placeholder, onType, onWords }: Props) {
  const add = () => {
    if (typed.trim()) onWords(withWord(words, typed), "");
  };
  return (
    <div className="space-y-2">
      <label className="block text-sm font-medium">
        {label}
        <span className="mt-1.5 flex gap-2 font-normal">
          <input
            aria-label={label}
            className={`${input} flex-1`}
            placeholder={placeholder}
            value={typed}
            onChange={(e) => onType(e.target.value)}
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
        <ul aria-label={`${label}: words`} className="flex flex-wrap gap-1.5">
          {words.map((word) => (
            <li key={word} className="flex items-center gap-1 rounded-full border border-zinc-300 py-0.5 pr-1 pl-3 text-sm dark:border-zinc-700">
              <span className="min-w-0">{word}</span>
              <button type="button" aria-label={`Remove ${word}`} className={`rounded-full px-1.5 ${muted} hover:text-zinc-950 dark:hover:text-zinc-50`} onClick={() => onWords(words.filter((other) => other !== word), typed)}>
                ×
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
