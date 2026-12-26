import type { CSSProperties, KeyboardEvent, Ref } from "react";
import { UnknownResultPanel } from "../../components/UnknownResultPanel";
import { btn, btnGhost, danger, link, muted } from "../../components/ui";
import { composeQualityFlags } from "../../lib/composeQuality";
import { canEdit, mediaChipLabel, similarityNote } from "../../lib/creator";
import { postLength } from "../../lib/postLength";
import type { OgcDraft } from "../../lib/types";
import { isPosted, type Part } from "./parts";

interface Props {
  part: Part;
  index: number;
  count: number;
  maxChars: number;
  similarityLimit: number;
  isBusy: boolean;
  ref: Ref<HTMLTextAreaElement>;
  onFocus: () => void;
  onText: (text: string) => void;
  onKeyDown: (e: KeyboardEvent<HTMLTextAreaElement>) => void;
  onDetach: (path: string) => void;
  onRemove: () => void;
  onSplit: () => void;
  onSetLimit: () => void;
  onDiscard: () => Promise<void>;
  onDecided: () => Promise<void>;
}

function MediaChips({ paths, isBusy, onDetach }: { paths: string[]; isBusy: boolean; onDetach: (path: string) => void }) {
  if (!paths.length) return null;
  return (
    <ul className="mt-2 flex flex-wrap gap-1.5 text-xs" aria-label="Attached media">
      {paths.map((path) => (
        <li key={path} className="flex items-center gap-1 rounded-full border border-zinc-300 py-0.5 pr-1 pl-2.5 dark:border-zinc-700" title={path}>
          {mediaChipLabel(path)}
          <button type="button" aria-label={`Remove ${mediaChipLabel(path)}`} className={`rounded-full px-1.5 ${muted} hover:text-zinc-950 dark:hover:text-zinc-50`} disabled={isBusy} onClick={() => onDetach(path)}>
            ×
          </button>
        </li>
      ))}
    </ul>
  );
}

function PartResult({ draft, onDecided, onDiscard }: { draft: OgcDraft; onDecided: () => Promise<void>; onDiscard: () => Promise<void> }) {
  if (draft.unknown_result) return <UnknownResultPanel result={draft.unknown_result} draftId={draft.id} onDecided={onDecided} onDiscard={onDiscard} />;
  if (draft.status === "failed") return <p className={`mt-2 text-sm ${danger}`}>{`Didn't post${draft.error_message ? `: ${draft.error_message}` : "."}`}</p>;
  if (draft.status === "unconfirmed" || draft.status === "publishing") return <p className={`mt-2 text-sm ${muted}`}>{draft.status === "publishing" ? "Checking…" : "Not confirmed yet"}</p>;
  return null;
}

function PostedPart({ draft }: { draft: OgcDraft }) {
  return (
    <div className="py-3">
      <p className="text-[15px] leading-[1.45] whitespace-pre-wrap">{draft.edited_text}</p>
      <p className={`mt-1 text-sm ${muted}`}>
        Posted
        {draft.published_url && (
          <>
            {" · "}
            <a className={link} href={draft.published_url} target="_blank" rel="noreferrer">
              View on X
            </a>
          </>
        )}
      </p>
    </div>
  );
}

function TooLong({ maxChars, isBusy, onSplit, onSetLimit }: Pick<Props, "maxChars" | "isBusy" | "onSplit" | "onSetLimit">) {
  return (
    <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-2 text-sm">
      <p className="min-w-0 flex-1 basis-72">{`X takes ${maxChars} characters in one post. If your account can post longer texts, change “Character limit” in Settings.`}</p>
      <span className="flex items-center">
        <button type="button" className={btnGhost} onClick={onSetLimit}>
          Change the limit
        </button>
        <button type="button" className={btn} disabled={isBusy} onClick={onSplit}>
          Split into a thread
        </button>
      </span>
    </div>
  );
}

export function ComposerPart({ part, index, count, maxChars, similarityLimit, isBusy, ref, onFocus, onText, onKeyDown, onDetach, onRemove, onSplit, onSetLimit, onDiscard, onDecided }: Props) {
  if (isPosted(part) && part.draft) return <PostedPart draft={part.draft} />;
  const length = postLength(part.text);
  const note = similarityNote(part.draft?.similarity ?? null, similarityLimit);
  const warnings = [...(note.tone === "warn" ? [note.text] : []), ...composeQualityFlags(part.text)];
  const isLocked = isBusy || (part.draft !== null && !canEdit(part.draft.status));
  const name = count > 1 ? `Part ${index + 1}` : "Post text";
  return (
    <div className="py-3" data-part={part.key}>
      <textarea
        ref={ref}
        aria-label={name}
        autoFocus
        className="block w-full resize-none bg-transparent text-[17px] leading-[1.45] outline-none placeholder:text-zinc-500"
        style={{ fieldSizing: "content", minHeight: count > 1 ? "3rem" : "6rem" } as CSSProperties}
        value={part.text}
        readOnly={isLocked}
        placeholder={index > 0 ? "The next part" : "What do you want to say?"}
        onFocus={onFocus}
        onChange={(e) => onText(e.target.value)}
        onKeyDown={onKeyDown}
      />
      <MediaChips paths={part.media} isBusy={isLocked} onDetach={onDetach} />
      {length > maxChars && <TooLong maxChars={maxChars} isBusy={isLocked} onSplit={onSplit} onSetLimit={onSetLimit} />}
      {warnings.map((warning) => (
        <p key={warning} className="mt-2 text-sm text-amber-600 dark:text-amber-200">
          {warning}
        </p>
      ))}
      {part.draft && <PartResult draft={part.draft} onDecided={onDecided} onDiscard={onDiscard} />}
      <div className={`mt-1 flex items-center justify-end gap-3 text-xs tabular-nums ${length > maxChars ? danger : muted}`}>
        <span aria-label="Characters">{`${length}/${maxChars}`}</span>
        {count > 1 && (
          <button type="button" className={`${link} ${muted}`} aria-label={`Remove part ${index + 1}`} disabled={isBusy} onClick={onRemove}>
            Remove
          </button>
        )}
      </div>
    </div>
  );
}
