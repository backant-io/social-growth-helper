import { useState } from "react";
import { btn, btnDanger, btnGhost, danger, EmptyBlock, list, LoadingBlock, Modal, muted } from "../../components/ui";
import { postConfirmMediaLine, savedEntries } from "../../lib/creator";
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

const isThread = (entry: SavedComposeDraft[]) => entry.length > 1;

function DeleteDialog({ entry, onBack, onDelete }: { entry: SavedComposeDraft[]; onBack: () => void; onDelete: () => void }) {
  return (
    <Modal
      title={isThread(entry) ? `Delete these ${entry.length} parts?` : "Delete this draft?"}
      onClose={onBack}
      actions={
        <>
          <button type="button" className={btn} data-autofocus onClick={onBack}>
            Back
          </button>
          <button type="button" className={btnDanger} onClick={onDelete}>
            Delete
          </button>
        </>
      }
    >
      <p className="line-clamp-6 text-sm break-words whitespace-pre-wrap">{entry.map(({ draft }) => draft.edited_text).join("\n\n")}</p>
    </Modal>
  );
}

export function DraftsPanel({ items, onChanged, onEdit, onWrite }: Props) {
  const [error, setError] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<SavedComposeDraft[] | null>(null);
  if (!items) return <LoadingBlock label="Loading drafts" />;

  const run = (work: () => Promise<unknown>) => {
    setError(null);
    void work().catch((e) => setError(errorText(e)));
  };
  const remove = async (entry: SavedComposeDraft[]) => {
    setDeleting(null);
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
                <p className={`mt-1 text-xs ${muted}`}>{[isThread(entry) ? `Thread, ${entry.length} parts` : null, postConfirmMediaLine(entry.flatMap(({ draft }) => draft.media_paths)), ago(entry[0].updated_at)].filter(Boolean).join(" · ")}</p>
              </div>
              <div className="flex shrink-0 items-center gap-1">
                <button type="button" className={btnGhost} onClick={() => setDeleting(entry)}>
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
      {deleting && <DeleteDialog entry={deleting} onBack={() => setDeleting(null)} onDelete={() => run(() => remove(deleting))} />}
    </div>
  );
}
