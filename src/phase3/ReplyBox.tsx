import { useCallback, useEffect, useRef, useState, type CSSProperties } from "react";
import { UnknownResultPanel } from "../components/UnknownResultPanel";
import { btn, btnDanger, Modal } from "../components/ui";
import { errorText } from "../lib/errors";
import { setAlsoLike, useAlsoLike } from "./alsoLike";
import { p3 } from "./api";
import { charInfo, publishLine } from "./logic";
import { changeReply, openReply, sendReply, showEarlierText, skipReply, textOf, typeReply, useReply, waitsForDraft, writeReply } from "./replies";
import type { DraftView, ModelProblem, QueueItem } from "./types";
import { muted, Notice } from "./ui";

interface Props {
  item: QueueItem;
  /** False while no reply model is assigned: the box stays editable but nothing is generated. */
  canDraft: boolean;
  onDismiss: (reason: string) => void;
  onChanged: () => void;
  /** Opens the draft for posts outside the Scout queue (First hour). Defaults to the Scout evaluation's draft. */
  openDraft?: () => Promise<DraftView>;
  /** False leaves the box empty until the user asks for a draft. */
  autoDraft?: boolean;
  isOwnPost?: boolean;
  skipHasUndo?: boolean;
  onModelProblem?: (problem: ModelProblem) => void;
}

const quiet = "rounded-full px-2.5 py-1 text-xs font-medium text-zinc-600 transition-colors hover:bg-zinc-100 hover:text-zinc-950 disabled:opacity-40 dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-zinc-50";
const likeSwitch =
  "relative h-4 w-7 shrink-0 appearance-none rounded-full bg-zinc-400 transition-colors before:absolute before:top-0.5 before:left-0.5 before:size-3 before:rounded-full before:bg-white before:transition-transform checked:bg-zinc-950 checked:before:translate-x-3 dark:bg-zinc-600 dark:checked:bg-zinc-50 dark:checked:before:bg-zinc-950";

/** The reply that sits under a post card: pre-filled, editable in place, one control for a fresh version. */
export function ReplyBox({ item, canDraft, onDismiss, onChanged, openDraft, autoDraft = true, isOwnPost = false, skipHasUndo = false, onModelProblem }: Props) {
  const evalId = item.evaluation_id;
  const openRef = useRef(openDraft);
  openRef.current = openDraft;
  const open = useCallback(() => (openRef.current ? openRef.current() : p3.draftOpen(evalId)), [evalId]);
  const reply = useReply(evalId);
  const { draft, error, saveProblem } = reply;
  const text = textOf(reply, item.draft_text);
  const alsoLike = useAlsoLike();
  const [near, setNear] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const started = useRef(false);

  useEffect(() => {
    const el = root.current;
    if (!el || near) return;
    if (typeof IntersectionObserver === "undefined") {
      setNear(true);
      return;
    }
    const io = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && setNear(true), { rootMargin: "500px" });
    io.observe(el);
    return () => io.disconnect();
  }, [near]);

  useEffect(() => {
    if (!near || started.current) return;
    started.current = true;
    void openReply(evalId, open, { shown: item.draft_text, canWrite: canDraft && autoDraft, onModelProblem });
  }, [near, evalId, open, item.draft_text, canDraft, autoDraft, onModelProblem]);

  const replyInstead = async () => {
    if (!draft) return;
    try {
      changeReply(evalId, { draft: await p3.draftSetMode(draft.id, "reply"), error: null });
    } catch (e) {
      changeReply(evalId, { error: errorText(e) });
    }
  };

  const regenerate = () => (draft ? writeReply(evalId, open, { shown: text, instruction: "regenerate", onModelProblem }) : openReply(evalId, open, { shown: item.draft_text, canWrite: true, onModelProblem }));

  const send = () => sendReply(evalId, { text: text.trim(), mode: quoting ? "quote" : "reply", alsoLike: canLike && alsoLike }, open, onChanged);

  const decided = async (draftId: string, answer: "on_x" | "not_on_x") => {
    changeReply(evalId, { draft: await p3.draftGet(draftId) });
    onChanged();
    if (answer === "not_on_x" && undecided) await send();
  };

  const status = draft?.status ?? item.draft_status;
  const sent = status === "published";
  const busy = reply.isSending || status === "queued_for_publish" || status === "publishing";
  const info = charInfo(text);
  const undecided = status === "unconfirmed";
  const unknown = draft?.unknown_result ?? null;
  const line = publishLine(status, draft ? draft.error_message : item.draft_error);
  const url = draft?.published_url ?? item.draft_published_url;

  const quoting = draft?.kind === "quote";
  const canLike = !quoting && !isOwnPost;
  const generating = reply.writingFrom !== null;
  const noun = quoting ? "quote" : "reply";

  const near280 = info.count > 240;
  const canUndo = reply.earlier.length > 0 && !(busy || sent || undecided);
  const canSend = !(busy || sent || undecided || waitsForDraft(reply) || !text.trim() || info.over);

  return (
    <div ref={root} className="space-y-2">
      <label htmlFor={`reply-${evalId}`} className="sr-only">
        Your {noun}
      </label>
      <div className={`rounded-2xl border bg-white px-3.5 pt-2.5 pb-2 transition-colors focus-within:border-zinc-900 dark:bg-zinc-950 dark:focus-within:border-zinc-100 ${info.over ? "border-rose-500" : "border-zinc-200 dark:border-zinc-800"}`}>
        <textarea
          id={`reply-${evalId}`}
          rows={2}
          value={text}
          disabled={busy || sent || undecided}
          placeholder={generating ? `Writing a ${noun} in your voice...` : canDraft ? (quoting ? "Add a comment" : "Post your reply") : `Write your ${noun}`}
          onChange={(e) => typeReply(evalId, e.target.value, open)}
          onKeyDown={(e) => {
            if (!(e.metaKey || e.ctrlKey)) return;
            if (e.key === "Enter") {
              e.preventDefault();
              if (canSend) void send();
            }
            if (e.key === "z" && canUndo && text === (draft?.initial_text ?? "")) {
              e.preventDefault();
              showEarlierText(evalId, text, open);
            }
          }}
          className="block w-full resize-none bg-transparent text-[15px] leading-[1.35] outline-none placeholder:text-zinc-500 disabled:opacity-70"
          style={{ fieldSizing: "content", minHeight: "2.75rem" } as CSSProperties}
        />
        <div className="mt-1 flex items-center justify-between gap-2">
          <div className="flex items-center gap-1">
            {!sent && (
              <button
                type="button"
                onClick={() => void regenerate()}
                disabled={generating || busy || undecided || !canDraft}
                aria-label={`Write a new ${noun}`}
                title={canDraft ? `Write a new ${noun}` : "Connect an AI in Settings first"}
                className="rounded-full p-1.5 text-zinc-500 transition-colors hover:bg-zinc-100 hover:text-zinc-950 disabled:opacity-40 dark:hover:bg-zinc-800 dark:hover:text-zinc-50"
              >
                <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" className={generating ? "animate-spin" : ""} aria-hidden="true">
                  <path d="M20 12a8 8 0 1 1-2.5-5.8" />
                  <path d="M20 4v5h-5" />
                </svg>
              </button>
            )}
            {canUndo && (
              <button type="button" onClick={() => showEarlierText(evalId, text, open)} title="Show the text before this one" className={quiet}>
                Undo
              </button>
            )}
            {!sent && quoting && (
              <button type="button" data-testid="quote-cancel" onClick={() => void replyInstead()} disabled={busy || undecided} className={quiet}>
                Reply instead
              </button>
            )}
            {!sent && (
              <button
                type="button"
                onClick={() => (skipHasUndo ? onDismiss("other") : skipReply(evalId, item.draft_text, () => onDismiss("other")))}
                disabled={busy}
                aria-label="Skip this post"
                title={busy ? "Your reply goes out now" : "Skip this post"}
                className="rounded-full p-1.5 text-zinc-500 transition-colors hover:bg-zinc-100 hover:text-zinc-950 disabled:opacity-40 dark:hover:bg-zinc-800 dark:hover:text-zinc-50"
              >
                <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" aria-hidden="true">
                  <path d="M6 6l12 12M18 6 6 18" />
                </svg>
              </button>
            )}
          </div>
          <div className="flex items-center gap-3">
            {canLike && !busy && !sent && (
              <label className={`flex items-center gap-2 text-xs ${muted}`}>
                <input type="checkbox" role="switch" className={likeSwitch} checked={alsoLike} onChange={(e) => setAlsoLike(e.target.checked)} />
                Like the post too
              </label>
            )}
            {near280 && <span className={`text-xs tabular-nums ${info.over ? "text-rose-600 dark:text-rose-400" : muted}`}>{280 - info.count}</span>}
            <button type="button" className="rounded-full bg-zinc-950 px-4 py-1.5 text-sm font-bold text-white transition-opacity hover:opacity-90 disabled:opacity-40 dark:bg-zinc-50 dark:text-zinc-950" disabled={!canSend} onClick={() => void send()}>
              {sent ? "Sent" : busy ? "Sending" : quoting ? "Quote" : "Reply"}
            </button>
          </div>
        </div>
      </div>

      {error && <Notice tone="error">{error}</Notice>}
      {saveProblem && !error && (
        <Notice tone="error">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <span>{saveProblem}</span>
            <button type="button" className={btn} onClick={() => typeReply(evalId, text, open)}>
              Try again
            </button>
          </div>
        </Notice>
      )}
      {line && line.action && !error && (
        <div className="flex items-center gap-3 text-sm">
          <span className={muted}>{line.reason ? `${line.text}: ${line.reason}` : line.text}</span>
          <button type="button" data-testid="publish-retry" className="rounded-full border border-zinc-300 px-3 py-1 text-xs font-bold hover:bg-zinc-100 disabled:opacity-40 dark:border-zinc-700 dark:hover:bg-zinc-800" disabled={!canSend} onClick={() => void send()}>
            {line.action}
          </button>
        </div>
      )}
      {unknown && draft && <UnknownResultPanel result={unknown} draftId={draft.id} onDecided={(answer) => decided(draft.id, answer)} onDiscard={() => p3.draftDiscard(draft.id, null).then(onChanged).catch((e) => changeReply(evalId, { error: errorText(e) }))} />}
      {line && !line.action && !sent && !unknown && (
        <p aria-live="polite" className={`text-sm ${muted}`}>
          {line.text}
        </p>
      )}
      {sent && (
        <p className={`text-sm ${muted}`}>
          Posted{line?.reason ? `. ${line.reason}` : ""}{" "}
          {url && (
            <a href={url} target="_blank" rel="noreferrer" className="underline">
              View on X
            </a>
          )}
        </p>
      )}
      {reply.isAskingToSkip && (
        <Modal
          title="Skip this post?"
          onClose={() => changeReply(evalId, { isAskingToSkip: false })}
          actions={
            <>
              <button type="button" data-autofocus className={btn} onClick={() => changeReply(evalId, { isAskingToSkip: false })}>
                Back
              </button>
              <button
                type="button"
                className={btnDanger}
                onClick={() => {
                  changeReply(evalId, { isAskingToSkip: false });
                  onDismiss("other");
                }}
              >
                Skip
              </button>
            </>
          }
        >
          <p className={`text-sm ${muted}`}>The text of your reply is deleted.</p>
        </Modal>
      )}
    </div>
  );
}
