import { useState } from "react";
import { UnknownResultPanel } from "../../components/UnknownResultPanel";
import { btn, btnGhost, btnPrimary, danger, EmptyBlock, input, link, list, LoadingBlock, muted, subTitle } from "../../components/ui";
import { bestTimeHourLabel, clockTime, nextBestTime, postConfirmMediaLine, queueDays, scheduleFromLocalInput, scheduleToLocalInput, threadTopic, type QueueEntry } from "../../lib/creator";
import { creatorApi } from "../../lib/creatorApi";
import { errorText, offlineActionHint, useOnlineStatus } from "../../lib/errors";
import { publishOwnPost } from "../../lib/publishOwnPost";
import type { BestTimeSuggestion, OgcDraft, PostQueueItem } from "../../lib/types";
import { useLoaded } from "../../lib/useLoaded";
import { PostDialog } from "./PostDialog";

interface Props {
  items: PostQueueItem[] | null;
  similarityLimit: number;
  onChanged: () => Promise<void>;
  onEdit: (drafts: OgcDraft[]) => Promise<void>;
  onWrite: () => void;
}

const loadBestTime = () => creatorApi().bestTime();

export function bestTimesLine({ status, hours, message }: BestTimeSuggestion): string {
  if (status !== "ready" || !hours.length) return message;
  return `Best times for you: ${hours.map(({ hour }) => bestTimeHourLabel(hour)).join(", ")}`;
}

function shortWhen(date: Date): string {
  const isToday = date.toDateString() === new Date().toDateString();
  return `${isToday ? "today" : date.toLocaleDateString("en-US", { weekday: "short" })}, ${clockTime(date)}`;
}

async function moveToDrafts({ id, items }: QueueEntry): Promise<void> {
  const api = creatorApi();
  for (const [index, item] of items.entries()) {
    await api.draftSave(item.draft_id, item.draft.viral_format_id, items.length > 1 ? threadTopic(id, index) : item.draft.topic_seed);
    await api.queueRemove(item.id);
  }
}

interface EntryProps {
  entry: QueueEntry;
  bestTime: Date | null;
  isBusy: boolean;
  onPost: () => void;
  onEdit: () => void;
  onUnqueue: () => void;
  onTime: (iso: string | null) => void;
  onDecided: () => Promise<void>;
}

function EntryRow({ entry, bestTime, isBusy, onPost, onEdit, onUnqueue, onTime, onDecided }: EntryProps) {
  const online = useOnlineStatus();
  const [first] = entry.items;
  const media = entry.items.flatMap(({ draft }) => draft.media_paths);
  const failed = entry.items.find(({ draft }) => draft.status === "failed")?.draft;
  const unknown = entry.items.find(({ draft }) => draft.unknown_result)?.draft;
  return (
    <li className="space-y-3 py-4">
      <div className="flex items-start justify-between gap-4">
        <div className="min-w-0">
          <p className="line-clamp-4 text-[15px] leading-[1.45] break-words whitespace-pre-wrap">{first.draft.edited_text}</p>
          <p className={`mt-1 text-xs ${muted}`}>{[entry.items.length > 1 ? `Thread, ${entry.items.length} parts` : null, postConfirmMediaLine(media)].filter(Boolean).join(" · ")}</p>
        </div>
        <button type="button" className={btnPrimary} disabled={isBusy || !online || Boolean(unknown)} title={offlineActionHint(online)} onClick={onPost}>
          Post
        </button>
      </div>
      {failed && <p className={`text-sm ${danger}`}>{`Didn't post: ${failed.error_message ?? "X did not accept it."}`}</p>}
      {unknown?.unknown_result && <UnknownResultPanel result={unknown.unknown_result} draftId={unknown.id} onDecided={onDecided} onDiscard={onDecided} />}
      <div className="flex flex-wrap items-center gap-2 text-sm">
        <input
          key={first.scheduled_for}
          type="datetime-local"
          aria-label="Day and time"
          className={input}
          defaultValue={scheduleToLocalInput(first.scheduled_for)}
          disabled={isBusy}
          onBlur={(e) => {
            const next = scheduleFromLocalInput(e.target.value);
            if (next !== first.scheduled_for) onTime(next);
          }}
        />
        {!first.scheduled_for && bestTime && (
          <button type="button" className={btn} disabled={isBusy} onClick={() => onTime(scheduleFromLocalInput(scheduleToLocalInput(bestTime.toISOString())))}>
            {`Best time: ${shortWhen(bestTime)}`}
          </button>
        )}
        <span className="ml-auto flex">
          <button type="button" className={btnGhost} disabled={isBusy} onClick={onEdit}>
            Edit
          </button>
          <button type="button" className={btnGhost} disabled={isBusy} onClick={onUnqueue}>
            Move to drafts
          </button>
        </span>
      </div>
    </li>
  );
}

export function QueuePanel({ items, similarityLimit, onChanged, onEdit, onWrite }: Props) {
  const best = useLoaded(loadBestTime);
  const [isBusy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<OgcDraft[] | null>(null);
  const [posted, setPosted] = useState<OgcDraft | null>(null);
  if (!items) return <LoadingBlock label="Loading the queue" />;

  const run = async (work: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    setPosted(null);
    try {
      await work();
      await onChanged();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const post = (drafts: OgcDraft[]) => {
    setConfirming(null);
    void run(async () => {
      const result = await publishOwnPost(creatorApi(), drafts);
      if (result.drafts.every((draft) => draft.status === "published")) setPosted(result.drafts[0]);
      else if (result.error && !result.drafts.some((draft) => draft.status === "failed")) throw new Error(result.error);
    });
  };
  const eachItem = (entry: QueueEntry, work: (item: PostQueueItem) => Promise<unknown>) =>
    run(async () => {
      for (const item of entry.items) await work(item);
    });
  const bestTime = nextBestTime(best.value?.hours ?? [], items.map((item) => item.scheduled_for));

  return (
    <div role="tabpanel" aria-label="Queue" className="space-y-6">
      {best.value && <p className={`text-sm ${muted}`}>{bestTimesLine(best.value)}</p>}
      {(error ?? best.error) && (
        <p role="alert" className={`text-sm ${danger}`}>
          {error ?? best.error}
        </p>
      )}
      {posted && (
        <p role="status" className="text-sm">
          Posted.{" "}
          {posted.published_url && (
            <a className={link} href={posted.published_url} target="_blank" rel="noreferrer">
              View on X
            </a>
          )}
        </p>
      )}
      {items.length === 0 ? (
        <EmptyBlock
          title="The queue is empty"
          action={
            <button type="button" className={btn} onClick={onWrite}>
              Write a post
            </button>
          }
        >
          Queue a post and it waits here for your click.
        </EmptyBlock>
      ) : (
        queueDays(items).map(({ label, entries }) => (
          <section key={label} aria-label={label} className="space-y-2">
            <h2 className={subTitle}>{label}</h2>
            <ul className={list}>
              {entries.map((entry) => (
                <EntryRow
                  key={entry.id}
                  entry={entry}
                  bestTime={bestTime}
                  isBusy={isBusy}
                  onPost={() => setConfirming(entry.items.map(({ draft }) => draft))}
                  onEdit={() => void run(() => onEdit(entry.items.map(({ draft }) => draft)))}
                  onUnqueue={() => void run(() => moveToDrafts(entry))}
                  onTime={(iso) => void eachItem(entry, (item) => creatorApi().queueReschedule(item.id, iso))}
                  onDecided={onChanged}
                />
              ))}
            </ul>
          </section>
        ))
      )}
      {confirming && <PostDialog drafts={confirming} similarityLimit={similarityLimit} onBack={() => setConfirming(null)} onPost={() => post(confirming)} />}
    </div>
  );
}
