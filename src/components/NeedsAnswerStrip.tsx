import { useState } from "react";
import { postConfirmMediaLine } from "../lib/creator";
import { creatorApi } from "../lib/creatorApi";
import { answerTitle, refreshNeedsAnswer, useNeedsAnswer, type NeedsAnswer } from "../lib/needsAnswer";
import { p3 } from "../phase3/api";
import { btn, btnPrimary, Modal, muted, Notice } from "./ui";
import { UnknownResultPanel } from "./UnknownResultPanel";

function publish(item: NeedsAnswer): Promise<unknown> {
  return item.kind === "post" ? creatorApi().publish(item.draft_id, item.text, item.media_paths) : p3.publishDraft(item.draft_id, item.text, item.kind);
}

function discard(item: NeedsAnswer): Promise<void> {
  return item.kind === "post" ? creatorApi().discard(item.draft_id) : p3.draftDiscard(item.draft_id, null);
}

export function NeedsAnswerStrip() {
  const { items, error: readError } = useNeedsAnswer();
  const [open, setOpen] = useState(false);
  const [confirming, setConfirming] = useState<NeedsAnswer | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (!open && items.length === 0 && !readError) return null;

  const run = async (work: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      await refreshNeedsAnswer();
      setBusy(false);
    }
  };

  const post = (item: NeedsAnswer) => {
    setConfirming(null);
    void run(() => publish(item));
  };

  return (
    <>
      <div role="status" className="flex flex-wrap items-center justify-between gap-3 border-b border-zinc-200 px-10 py-2 text-sm dark:border-zinc-800">
        <span>{readError ? `The posts that need your answer could not be read: ${readError}` : `${items.length} ${items.length === 1 ? "post needs" : "posts need"} your answer`}</span>
        <button type="button" className={btn} onClick={() => (readError ? void refreshNeedsAnswer() : setOpen(true))}>
          {readError ? "Try again" : "Open"}
        </button>
      </div>
      {open && confirming && (
        <Modal
          title={`Post this to X? ${answerTitle(confirming)}`}
          onClose={() => setConfirming(null)}
          actions={
            <>
              <button type="button" className={btn} onClick={() => setConfirming(null)}>
                Back
              </button>
              <button type="button" className={btnPrimary} onClick={() => post(confirming)}>
                Post
              </button>
            </>
          }
        >
          <blockquote className="rounded-lg border border-zinc-200 bg-zinc-50 p-3 text-sm whitespace-pre-wrap dark:border-zinc-800 dark:bg-zinc-900">{confirming.text}</blockquote>
          {postConfirmMediaLine(confirming.media_paths) && <p className={`mt-2 text-xs ${muted}`}>{postConfirmMediaLine(confirming.media_paths)}</p>}
        </Modal>
      )}
      {open && !confirming && (
        <Modal
          title="Needs your answer"
          wide
          onClose={() => setOpen(false)}
          actions={
            <button type="button" className={btn} onClick={() => setOpen(false)}>
              Close
            </button>
          }
        >
          {error && <Notice tone="error">{error}</Notice>}
          {items.length === 0 && <p className={`text-sm ${muted}`}>{busy ? "Checking…" : "Nothing waits for you."}</p>}
          <ul className="divide-y divide-zinc-200 dark:divide-zinc-800">
            {items.map((item) => (
              <li key={item.draft_id} className="py-4 text-sm">
                <p className="font-medium">
                  {item.post_url ? (
                    <a className="underline" href={item.post_url} target="_blank" rel="noreferrer">
                      {answerTitle(item)}
                    </a>
                  ) : (
                    answerTitle(item)
                  )}
                </p>
                <p className="mt-1 line-clamp-4 whitespace-pre-wrap">{item.text}</p>
                {item.unknown_result && (
                  <UnknownResultPanel
                    result={item.unknown_result}
                    draftId={item.draft_id}
                    onDecided={async (answer) => {
                      if (answer === "not_on_x" && item.status === "unconfirmed") setConfirming(item);
                    }}
                    onDiscard={() => run(() => discard(item))}
                  />
                )}
                {item.status === "failed" && (
                  <div className="mt-2 flex flex-wrap items-center gap-2">
                    <span className={muted}>{`Didn't post: ${item.reason ?? ""}`}</span>
                    <button type="button" className={btn} disabled={busy} onClick={() => setConfirming(item)}>
                      Try again
                    </button>
                    <button type="button" className={btn} disabled={busy} onClick={() => void run(() => discard(item))}>
                      Discard
                    </button>
                  </div>
                )}
              </li>
            ))}
          </ul>
        </Modal>
      )}
    </>
  );
}
