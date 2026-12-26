import { useCallback, useState } from "react";
import { InlineModelGuard } from "../../components/InlineModelGuard";
import { btn, danger, Disclosure, EmptyBlock, link, list, LoadingBlock, muted } from "../../components/ui";
import { XPostCard } from "../../components/XPostCard";
import { errorText } from "../../lib/errors";
import { inboxApi, inboxAsQueueItem, type InboxItem } from "../../lib/inboxApi";
import type { Go } from "../../lib/place";
import { useLoaded, WINDOW_FOCUS } from "../../lib/useLoaded";
import { p3 } from "../../phase3/api";
import { ReplyBox } from "../../phase3/ReplyBox";

const EVENTS = ["publish:update", "growth:first_hour", "inbox:updated"];
const CHECK_EVENTS = ["scout:finished", WINDOW_FOCUS];
const loadItems = () => inboxApi().list();
const loadCompletion = () => p3.completionStatus();

function WaitingCard({ item, canDraft, onChanged, onDismiss }: { item: InboxItem; canDraft: boolean; onChanged: () => void; onDismiss: () => void }) {
  return (
    <li>
      {item.your_text && (
        <p className={`truncate px-4 pt-3 text-sm ${muted}`}>
          On your post: <span>{item.your_text}</span>
        </p>
      )}
      <XPostCard handle={item.handle} name={item.author_name ?? undefined} avatarUrl={item.avatar_url} postedAt={item.posted_at} text={item.text} media={item.media} url={item.url}>
        <ReplyBox item={inboxAsQueueItem(item)} canDraft={canDraft} openDraft={() => inboxApi().openDraft(item)} onDismiss={onDismiss} onChanged={onChanged} />
      </XPostCard>
    </li>
  );
}

export function RepliesPanel({ go, onChanged }: { go: Go; onChanged: () => void }) {
  const items = useLoaded(loadItems, EVENTS);
  const { reload: reloadItems } = items;
  const reload = useCallback(async () => {
    await reloadItems();
    onChanged();
  }, [reloadItems, onChanged]);
  const [isLooking, setLooking] = useState(true);
  const checkForNew = useCallback(async () => {
    setLooking(true);
    try {
      const count = await inboxApi().check();
      if (count > 0) await reload();
      return count;
    } finally {
      setLooking(false);
    }
  }, [reload]);
  const checked = useLoaded(checkForNew, CHECK_EVENTS);
  const completion = useLoaded(loadCompletion);
  const [skipped, setSkipped] = useState<InboxItem | null>(null);
  const [error, setError] = useState<string | null>(null);
  const canDraft = completion.value?.drafting ?? false;

  if (!items.value) return items.error ? <p className={`text-sm ${danger}`}>{items.error}</p> : <LoadingBlock label="Loading replies" />;
  const waiting = items.value.filter((item) => item.status === "waiting");
  const answered = items.value.filter((item) => item.status === "replied");
  const change = (work: Promise<void>, nowSkipped: InboxItem | null) =>
    void work
      .then(() => {
        setError(null);
        setSkipped(nowSkipped);
        return reload();
      })
      .catch((e) => setError(errorText(e)));
  const problem = error ?? items.error;

  return (
    <div role="tabpanel" aria-label="Replies" className="space-y-6">
      {completion.value && !canDraft && <InlineModelGuard compact taskType="reply_drafting" onAssigned={completion.reload} onGoToSettings={() => go({ section: "settings", tab: "models" })} />}
      {problem && (
        <p role="alert" className={`text-sm ${danger}`}>
          {problem}
        </p>
      )}
      {checked.error && !isLooking && (
        <p role="alert" className="flex flex-wrap items-center gap-3 text-sm">
          <span>{checked.error}</span>
          <button type="button" className={btn} onClick={() => void checked.reload()}>
            Try again
          </button>
        </p>
      )}
      {skipped && (
        <p role="status" className="flex flex-wrap items-center gap-3 text-sm">
          <span>Skipped {skipped.author_name ?? `@${skipped.handle}`}.</span>
          <button type="button" className={btn} onClick={() => change(inboxApi().restore(skipped.id), null)}>
            Undo
          </button>
        </p>
      )}
      {waiting.length === 0 && isLooking && <EmptyBlock title="Looking for new replies">The app reads your mentions on X.</EmptyBlock>}
      {waiting.length === 0 && !isLooking && !checked.error && (
        <EmptyBlock
          title="Nobody waits for you"
          action={
            <button type="button" className={btn} onClick={() => go({ section: "scout", setup: false })}>
              Open Scout
            </button>
          }
        >
          Mentions and replies to your posts show up here.
        </EmptyBlock>
      )}
      {waiting.length > 0 && (
        <ul aria-label="Waiting" className={list}>
          {waiting.map((item) => (
            <WaitingCard key={item.id} item={item} canDraft={canDraft} onChanged={() => void reload()} onDismiss={() => change(inboxApi().dismiss(item.id), item)} />
          ))}
        </ul>
      )}
      {answered.length > 0 && (
        <Disclosure summary={`Answered (${answered.length})`}>
          <ul className="space-y-2 text-sm">
            {answered.map((item) => (
              <li key={item.id} className="flex items-baseline justify-between gap-4">
                <span className="min-w-0 truncate">
                  <span className="font-medium">@{item.handle}</span> <span className={muted}>{item.text}</span>
                </span>
                <a className={`shrink-0 ${link}`} href={item.url} target="_blank" rel="noreferrer">
                  View on X
                </a>
              </li>
            ))}
          </ul>
        </Disclosure>
      )}
    </div>
  );
}
