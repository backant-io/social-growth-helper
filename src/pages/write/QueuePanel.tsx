import { useCallback, useState } from "react";
import { ReadFailure } from "../../components/ReadFailure";
import { UnknownResultPanel } from "../../components/UnknownResultPanel";
import { btn, btnGhost, btnPrimary, danger, EmptyBlock, link, list, LoadingBlock, muted, subTitle } from "../../components/ui";
import { bestTimeHourLabel, canEdit, entryDrafts, nextBestTime, postConfirmMediaLine, queueDays, statusLabel, threadTopic, type QueueEntry } from "../../lib/creator";
import { creatorApi } from "../../lib/creatorApi";
import { errorText, offlineActionHint, useOnlineStatus } from "../../lib/errors";
import { publishOwnPost } from "../../lib/publishOwnPost";
import type { BestTimeSuggestion, CreatorSettings, OgcDraft, PostQueueItem } from "../../lib/types";
import { useLoaded } from "../../lib/useLoaded";
import { useCompose } from "./compose";
import { draftsOf, isNewerThanStored, whyNotPost } from "./parts";
import { PostDialog } from "./PostDialog";
import { QueueTime } from "./QueueTime";

interface Props {
  items: PostQueueItem[] | null;
  settings: CreatorSettings;
  onChanged: () => Promise<void>;
  onEdit: (drafts: OgcDraft[]) => Promise<void>;
  onWrite: () => void;
}

const PUBLISH_EVENTS = ["publish:update"];

const loadBestTime = () => creatorApi().bestTime();
const discard = (draft: OgcDraft) => creatorApi().discard(draft.id);

export function bestTimesLine({ status, hours, message }: BestTimeSuggestion): string {
  if (status !== "ready" || !hours.length) return message;
  return `Best times for you: ${hours.map(({ hour }) => bestTimeHourLabel(hour)).join(", ")}`;
}

async function moveToDrafts({ id, items }: QueueEntry): Promise<void> {
  for (const [index, { draft_id, draft }] of items.entries()) {
    await creatorApi().draftSave(draft_id, draft.viral_format_id, items.length > 1 ? threadTopic(id, index) : draft.topic_seed);
  }
}

function SentLine({ draft, onDecided }: { draft: OgcDraft; onDecided: () => Promise<void> }) {
  if (draft.unknown_result) return <UnknownResultPanel result={draft.unknown_result} draftId={draft.id} onDecided={onDecided} onDiscard={() => discard(draft).then(onDecided)} />;
  if (canEdit(draft.status)) return null;
  return (
    <p role="status" className="text-sm">
      {draft.status === "published" ? "Posted." : statusLabel(draft.status)}{" "}
      {draft.published_url && (
        <a className={link} href={draft.published_url} target="_blank" rel="noreferrer">
          View on X
        </a>
      )}
    </p>
  );
}

interface EntryProps {
  entry: QueueEntry;
  bestTime: Date | null;
  isBusy: boolean;
  isNewerInWrite: boolean;
  maxChars: number;
  onPost: () => void;
  onEdit: () => void;
  onUnqueue: () => void;
  onTime: (iso: string | null) => void;
  onDecided: () => Promise<void>;
}

function EntryRow({ entry, bestTime, isBusy, isNewerInWrite, maxChars, onPost, onEdit, onUnqueue, onTime, onDecided }: EntryProps) {
  const online = useOnlineStatus();
  const [first] = entry.items;
  const drafts = entryDrafts(entry);
  const media = entry.items.flatMap(({ draft }) => draft.media_paths);
  const failed = drafts.find(({ status }) => status === "failed");
  const waiting = drafts.find(({ status, unknown_result }) => unknown_result || status === "unconfirmed" || status === "publishing");
  const problem = whyNotPost(drafts, maxChars);
  const onX = drafts.filter(({ status }) => status === "published").length;
  return (
    <li className="space-y-3 py-4">
      <div className="flex items-start justify-between gap-4">
        <div className="min-w-0">
          <p className="line-clamp-4 text-[15px] leading-[1.45] break-words whitespace-pre-wrap">{first.draft.edited_text}</p>
          <p className={`mt-1 text-xs ${muted}`}>{[drafts.length > 1 ? `Thread, ${drafts.length} parts` : null, onX > 0 ? `${onX} on X` : null, postConfirmMediaLine(media)].filter(Boolean).join(" · ")}</p>
        </div>
        <button type="button" className={btnPrimary} disabled={isBusy || !online || Boolean(waiting) || problem !== null} title={offlineActionHint(online)} onClick={onPost}>
          Post
        </button>
      </div>
      {isNewerInWrite && <p className="text-sm">You changed this text in Write. Select Queue there to use the new text.</p>}
      {problem && <p className="text-sm">{`${problem} Select Edit to change it.`}</p>}
      {failed && <p className={`text-sm ${danger}`}>{`Didn't post: ${failed.error_message ?? "X did not accept it."}`}</p>}
      {waiting && <SentLine draft={waiting} onDecided={onDecided} />}
      <div className="flex flex-wrap items-center gap-2 text-sm">
        <QueueTime key={first.scheduled_for} time={first.scheduled_for} bestTime={bestTime} isBusy={isBusy} onTime={onTime} />
        <span className="ml-auto flex">
          <button type="button" className={btnGhost} disabled={isBusy} onClick={onEdit}>
            Edit
          </button>
          {drafts.length === entry.items.length && (
            <button type="button" className={btnGhost} disabled={isBusy} onClick={onUnqueue}>
              Move to drafts
            </button>
          )}
        </span>
      </div>
    </li>
  );
}

export function QueuePanel({ items, settings, onChanged, onEdit, onWrite }: Props) {
  const best = useLoaded(loadBestTime);
  const [isBusy, setBusy] = useState(false);
  const [goesOut, setGoesOut] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<OgcDraft[] | null>(null);
  const [result, setResult] = useState<OgcDraft | null>(null);
  const loadSent = useCallback(async () => result && ((await creatorApi().drafts([result.id]))[0] ?? result), [result]);
  const sent = useLoaded(loadSent, PUBLISH_EVENTS);
  const newerInWrite = new Set(draftsOf(useCompose().parts.filter(isNewerThanStored)).map(({ id }) => id));
  if (!items) return <LoadingBlock label="Loading the queue" />;

  const run = async (work: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      await work();
      await onChanged();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const post = async (drafts: OgcDraft[]) => {
    const ids = drafts.map(({ id }) => id);
    setConfirming(null);
    setError(null);
    setResult(null);
    setGoesOut((others) => [...others, ...ids]);
    const after = await publishOwnPost(creatorApi(), drafts);
    if (!after.drafts.some(({ status }) => canEdit(status))) setResult(after.drafts.find(({ status }) => status !== "published") ?? after.drafts[0]);
    else if (after.error && !after.drafts.some(({ status }) => status === "failed")) setError(after.error);
    await onChanged();
    setGoesOut((others) => others.filter((id) => !ids.includes(id)));
  };
  const eachItem = (entry: QueueEntry, work: (item: PostQueueItem) => Promise<unknown>) =>
    run(async () => {
      for (const item of entry.items) await work(item);
    });
  const bestTime = nextBestTime(best.value?.hours ?? [], items.map((item) => item.scheduled_for));

  return (
    <div role="tabpanel" aria-label="Queue" className="space-y-6">
      {best.value && <p className={`text-sm ${muted}`}>{bestTimesLine(best.value)}</p>}
      {best.error && <ReadFailure what="your best times" error={best.error} reload={best.reload} />}
      {error && (
        <p role="alert" className={`text-sm ${danger}`}>
          {error}
        </p>
      )}
      {sent.value && <SentLine draft={sent.value} onDecided={() => Promise.all([sent.reload(), onChanged()]).then(() => undefined)} />}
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
                  isBusy={isBusy || entryDrafts(entry).some(({ id }) => goesOut.includes(id))}
                  isNewerInWrite={entry.items.some(({ draft_id }) => newerInWrite.has(draft_id))}
                  maxChars={settings.max_chars}
                  onPost={() => setConfirming(entryDrafts(entry))}
                  onEdit={() => void run(() => onEdit(entryDrafts(entry)))}
                  onUnqueue={() => void run(() => moveToDrafts(entry))}
                  onTime={(iso) => void eachItem(entry, (item) => creatorApi().queueReschedule(item.id, iso))}
                  onDecided={onChanged}
                />
              ))}
            </ul>
          </section>
        ))
      )}
      {confirming && <PostDialog drafts={confirming} similarityLimit={settings.similarity_threshold} onBack={() => setConfirming(null)} onPost={() => void post(confirming)} />}
    </div>
  );
}
