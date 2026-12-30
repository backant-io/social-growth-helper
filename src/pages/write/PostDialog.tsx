import { btn, btnPrimary, Modal, muted } from "../../components/ui";
import { composeQualityFlags } from "../../lib/composeQuality";
import { hasPlaceholders, postConfirmMediaLine } from "../../lib/creator";
import type { OgcDraft } from "../../lib/types";

interface Props {
  drafts: OgcDraft[];
  similarityLimit: number;
  onBack: () => void;
  onPost: () => void;
}

export function postWarnings(draft: OgcDraft, similarityLimit: number): string[] {
  const copied = draft.similarity !== null && draft.similarity >= similarityLimit ? [`${Math.round(draft.similarity * 100)}% of the words are the same as in the source post.`] : [];
  const unfinished = hasPlaceholders(draft.edited_text) ? ["It still has {placeholders} to fill in."] : [];
  return [...copied, ...unfinished, ...composeQualityFlags(draft.edited_text)];
}

export function PostDialog({ drafts, similarityLimit, onBack, onPost }: Props) {
  const open = drafts.filter((draft) => draft.status !== "published");
  const title = open.length === 1 ? "Post this to X?" : `Post these ${open.length} parts to X?`;
  return (
    <Modal
      title={title}
      onClose={onBack}
      actions={
        <>
          <button type="button" className={btn} onClick={onBack}>
            Back
          </button>
          <button type="button" className={btnPrimary} data-autofocus onClick={onPost}>
            Post
          </button>
        </>
      }
    >
      <ol className="space-y-3" tabIndex={0} aria-label="Text to post">
        {open.map((draft) => (
          <li key={draft.id}>
            {drafts.length > 1 && <p className={`mb-1 text-xs ${muted}`}>{`Part ${drafts.indexOf(draft) + 1} of ${drafts.length}`}</p>}
            <blockquote className="rounded-lg border border-zinc-200 bg-zinc-50 p-3 text-sm break-words whitespace-pre-wrap dark:border-zinc-800 dark:bg-zinc-900">{draft.edited_text}</blockquote>
            {draft.media_paths.length > 0 && <p className={`mt-1.5 text-xs ${muted}`}>{postConfirmMediaLine(draft.media_paths)}</p>}
            {postWarnings(draft, similarityLimit).map((warning) => (
              <p key={warning} className="mt-1.5 text-sm text-amber-600 dark:text-amber-200">
                {warning}
              </p>
            ))}
          </li>
        ))}
      </ol>
    </Modal>
  );
}
