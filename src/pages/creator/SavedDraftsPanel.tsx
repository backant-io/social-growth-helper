import { useState } from "react";
import { muted } from "../../components/ui";
import { creatorApi } from "../../lib/creatorApi";
import type { SavedComposeDraft } from "../../lib/types";

interface Props {
  items: SavedComposeDraft[];
  onChanged: (items: SavedComposeDraft[]) => void;
  onResume: (item: SavedComposeDraft) => void;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}

const preview = (text: string) => {
  const one = text.trim().replace(/\s+/g, " ");
  return one.length > 120 ? `${one.slice(0, 117)}…` : one;
};

/**
 * Explicitly saved Compose drafts. Resume opens them for editing;
 * nothing posts until Post + confirm.
 */
export function SavedDraftsPanel({ items, onChanged, onResume, open: openProp, onOpenChange }: Props) {
  const api = creatorApi();
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [openLocal, setOpenLocal] = useState(false);
  const open = openProp ?? openLocal;
  const setOpen = (next: boolean) => {
    setOpenLocal(next);
    onOpenChange?.(next);
  };

  if (items.length === 0) return null;

  async function run<T>(key: string, fn: () => Promise<T>): Promise<T | undefined> {
    setBusy(key);
    setError(null);
    try {
      return await fn();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      return undefined;
    } finally {
      setBusy(null);
    }
  }

  return (
    <details
      className="pt-2"
      open={open}
      onToggle={(e) => setOpen((e.target as HTMLDetailsElement).open)}
    >
      <summary className={`cursor-pointer list-none text-sm ${muted} hover:text-zinc-950 dark:hover:text-zinc-50`}>
        ▸ Saved drafts ({items.length})
      </summary>
      <ul className="mt-2 divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800" aria-label="Saved drafts">
        {items.map((item) => (
          <li key={item.id} className="py-3">
            <p className="text-sm leading-snug whitespace-pre-wrap">{preview(item.draft.edited_text)}</p>
            <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
              {item.topic ? <span className={muted}>“{item.topic}”</span> : <span className={muted}>Saved</span>}
              <button
                type="button"
                className="underline-offset-2 hover:underline disabled:opacity-40"
                disabled={busy !== null}
                title="Open in Compose — still needs Post confirm to publish"
                onClick={() =>
                  void run(`resume-${item.id}`, async () => {
                    const resumed = await api.draftResume(item.id);
                    onResume(resumed);
                    onChanged(await api.savesList());
                  })
                }
              >
                Resume
              </button>
              <button
                type="button"
                className={`${muted} underline-offset-2 hover:underline disabled:opacity-40`}
                disabled={busy !== null}
                onClick={() =>
                  void run(`del-${item.id}`, async () => {
                    await api.draftSaveDelete(item.id);
                    onChanged(await api.savesList());
                  })
                }
              >
                Delete
              </button>
            </div>
          </li>
        ))}
      </ul>
      {error && <p className="mt-2 text-sm text-rose-600 dark:text-rose-400">{error}</p>}
      <p className={`mt-2 text-xs ${muted}`}>Nothing posts until you confirm.</p>
    </details>
  );
}
