import { useState } from "react";
import { btn, btnPrimary, muted, Modal } from "../../components/ui";
import { offlineActionHint, useOnlineStatus } from "../../lib/errors";
import { postConfirmMediaLine, queueWhenLabel, scheduleFromLocalInput, scheduleToLocalInput } from "../../lib/creator";
import { outcomeLine } from "./DraftRow";
import { UnknownResultPanel } from "../../components/UnknownResultPanel";
import { creatorApi } from "../../lib/creatorApi";
import { publishOwnPost } from "../../lib/publishOwnPost";
import type { OgcDraft, PostQueueItem } from "../../lib/types";

interface Props {
  items: PostQueueItem[];
  locked: boolean;
  onChanged: (items: PostQueueItem[]) => void;
  onDraftChanged: (d: OgcDraft) => void;
}

const preview = (text: string) => {
  const one = text.trim().replace(/\s+/g, " ");
  return one.length > 120 ? `${one.slice(0, 117)}…` : one;
};

/**
 * One calm place to see queued Creator drafts. Timed slots are reminders only —
 * Post always opens the same confirm dialog; nothing sends unattended.
 */
export function QueuePanel({ items, locked, onChanged, onDraftChanged }: Props) {
  const api = creatorApi();
  const online = useOnlineStatus();
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<PostQueueItem | null>(null);
  const [editingId, setEditingId] = useState<string | null>(null);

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

  async function refresh() {
    onChanged(await api.queueList());
  }

  async function confirmPublish() {
    if (!online || !confirming) return;
    const target = confirming;
    setConfirming(null);
    const result = await run(`post-${target.id}`, () => publishOwnPost(api, target.draft));
    if (!result) return;
    onDraftChanged(result.draft);
    await run(`post-${target.id}`, refresh);
    setError(result.error);
  }

  return (
    <section className="space-y-2" aria-label="Queue">
      <h2 className={`text-sm font-medium ${muted}`}>
        Queue · {items.length}
      </h2>
      <ul className="divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
        {items.map((item) => {
          const when = queueWhenLabel(item.scheduled_for);
          const editing = editingId === item.id;
          return (
            <li key={item.id} className="py-3">
              <p className="text-sm leading-snug whitespace-pre-wrap">{preview(item.draft.edited_text)}</p>
              {item.draft.unknown_result && <UnknownResultPanel result={item.draft.unknown_result} draftId={item.draft_id} onDecided={refresh} onDiscard={refresh} />}
              {outcomeLine(item.draft)?.reason && <p className={`mt-1 text-sm ${muted}`}>{`Didn't post: ${outcomeLine(item.draft)?.reason}`}</p>}
              {postConfirmMediaLine(item.draft.media_paths) && (
                <p className={`mt-1 text-xs ${muted}`}>{postConfirmMediaLine(item.draft.media_paths)}</p>
              )}
              <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
                <span className={muted}>{when}</span>
                <button
                  type="button"
                  className="underline-offset-2 hover:underline disabled:opacity-40"
                  disabled={busy !== null || locked || !online || !item.draft.edited_text.trim()}
                  title={offlineActionHint(online) ?? (locked ? "Finish setup first" : "Opens confirm — nothing posts until you confirm")}
                  onClick={() => setConfirming(item)}
                >
                  Post
                </button>
                <button
                  type="button"
                  className={`${muted} underline-offset-2 hover:underline disabled:opacity-40`}
                  disabled={busy !== null}
                  onClick={() => setEditingId(editing ? null : item.id)}
                >
                  {editing ? "Done" : "Reschedule"}
                </button>
                <button
                  type="button"
                  className={`${muted} underline-offset-2 hover:underline disabled:opacity-40`}
                  disabled={busy !== null}
                  onClick={() =>
                    void run(`rm-${item.id}`, async () => {
                      await api.queueRemove(item.id);
                      await refresh();
                    })
                  }
                >
                  Remove
                </button>
              </div>
              {editing && (
                <form
                  className="mt-2 flex flex-wrap items-center gap-2"
                  onSubmit={(e) => {
                    e.preventDefault();
                    const fd = new FormData(e.currentTarget);
                    const raw = String(fd.get("when") ?? "");
                    void run(`when-${item.id}`, async () => {
                      await api.queueReschedule(item.id, scheduleFromLocalInput(raw));
                      setEditingId(null);
                      await refresh();
                    });
                  }}
                >
                  <label className="flex items-center gap-2 text-sm">
                    <span className={muted}>When</span>
                    <input
                      name="when"
                      type="datetime-local"
                      defaultValue={scheduleToLocalInput(item.scheduled_for)}
                      className="rounded border border-zinc-300 bg-transparent px-2 py-1 text-sm dark:border-zinc-700"
                    />
                  </label>
                  <button type="submit" className={btn} disabled={busy !== null}>
                    Save
                  </button>
                  <button
                    type="button"
                    className={btn}
                    disabled={busy !== null}
                    onClick={() =>
                      void run(`next-${item.id}`, async () => {
                        await api.queueReschedule(item.id, null);
                        setEditingId(null);
                        await refresh();
                      })
                    }
                  >
                    Next
                  </button>
                </form>
              )}
            </li>
          );
        })}
      </ul>
      {error && <p className="text-sm text-rose-600 dark:text-rose-400">{error}</p>}
      <p className={`text-xs ${muted}`}>Nothing posts until you confirm.</p>

      {confirming && (
        <Modal
          title="Post this to X?"
          onClose={() => setConfirming(null)}
          actions={
            <>
              <button type="button" className={btn} onClick={() => setConfirming(null)}>
                Back
              </button>
              <button
                type="button"
                className={btnPrimary}
                disabled={!online}
                title={offlineActionHint(online)}
                autoFocus
                onClick={() => void confirmPublish()}
              >
                Post
              </button>
            </>
          }
        >
          <blockquote className="rounded-lg border border-zinc-200 bg-zinc-50 p-3 text-sm whitespace-pre-wrap dark:border-zinc-800 dark:bg-zinc-900">
            {confirming.draft.edited_text}
          </blockquote>
          {postConfirmMediaLine(confirming.draft.media_paths) && (
            <p className={`mt-2 text-xs ${muted}`}>{postConfirmMediaLine(confirming.draft.media_paths)}</p>
          )}
        </Modal>
      )}
    </section>
  );
}
