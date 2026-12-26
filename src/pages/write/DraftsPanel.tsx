import { useState } from "react";
import { btn, btnGhost, danger, EmptyBlock, list, LoadingBlock, muted } from "../../components/ui";
import { savedEntries } from "../../lib/creator";
import { creatorApi } from "../../lib/creatorApi";
import { errorText } from "../../lib/errors";
import { ago } from "../../lib/growth";
import type { OgcDraft, SavedComposeDraft } from "../../lib/types";
import { discardLoose } from "./compose";

interface Props {
  items: SavedComposeDraft[] | null;
  onChanged: () => Promise<void>;
  onEdit: (drafts: OgcDraft[]) => Promise<void>;
  onWrite: () => void;
}

export function DraftsPanel({ items, onChanged, onEdit, onWrite }: Props) {
  const [error, setError] = useState<string | null>(null);
  if (!items) return <LoadingBlock label="Loading drafts" />;

  const run = (work: () => Promise<unknown>) => {
    setError(null);
    void work().catch((e) => setError(errorText(e)));
  };
  const remove = async (entry: SavedComposeDraft[]) => {
    for (const { id } of entry) await creatorApi().draftSaveDelete(id);
    await discardLoose(creatorApi(), entry.map(({ draft }) => draft));
    await onChanged();
  };

  return (
    <div role="tabpanel" aria-label="Drafts" className="space-y-4">
      {error && (
        <p role="alert" className={`text-sm ${danger}`}>
          {error}
        </p>
      )}
      {items.length === 0 ? (
        <EmptyBlock
          title="No drafts"
          action={
            <button type="button" className={btn} onClick={onWrite}>
              Write a post
            </button>
          }
        >
          Select Save while you write to keep a text for later.
        </EmptyBlock>
      ) : (
        <ul className={list}>
          {savedEntries(items).map((entry) => (
            <li key={entry[0].id} className="flex items-start justify-between gap-4 py-3.5">
              <div className="min-w-0">
                <p className="line-clamp-3 text-[15px] leading-[1.45] break-words whitespace-pre-wrap">{entry[0].draft.edited_text}</p>
                <p className={`mt-1 text-xs ${muted}`}>{[entry.length > 1 ? `Thread, ${entry.length} parts` : null, ago(entry[0].updated_at)].filter(Boolean).join(" · ")}</p>
              </div>
              <div className="flex shrink-0 items-center gap-1">
                <button type="button" className={btnGhost} onClick={() => run(() => remove(entry))}>
                  Delete
                </button>
                <button type="button" className={btn} onClick={() => run(() => onEdit(entry.map(({ draft }) => draft)))}>
                  Continue
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
