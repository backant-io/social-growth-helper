import { useCallback, useRef, useState } from "react";
import { ModelProblemNotice } from "../../components/ModelProblemNotice";
import { NotRead, ReadFailure } from "../../components/ReadFailure";
import { InlineModelGuard } from "../../components/InlineModelGuard";
import { ActionNotice, btn, danger, Disclosure, EmptyBlock, link, list, muted } from "../../components/ui";
import { XPostCard } from "../../components/XPostCard";
import { errorText } from "../../lib/errors";
import { inboxApi, inboxAsQueueItem, type InboxItem } from "../../lib/inboxApi";
import type { Go } from "../../lib/place";
import { ignoreClicksAfterAMove } from "../../lib/steadyClicks";
import { useLoaded, WINDOW_FOCUS } from "../../lib/useLoaded";
import { useSteadyOrder } from "../../lib/useSteadyOrder";
import { p3 } from "../../phase3/api";
import { ReplyBox } from "../../phase3/ReplyBox";

const EVENTS = ["publish:update", "growth:first_hour", "inbox:updated"];
const CHECK_EVENTS = ["scout:finished", "kill:changed", WINDOW_FOCUS];
const LOOK_AGAIN_AFTER_MS = 15 * 60_000;
const loadItems = () => inboxApi().list();
const loadCompletion = () => p3.completionStatus();
const idOf = (item: InboxItem) => item.id;

function WaitingCard({ item, canDraft, isModelBroken, onChanged, onDismiss, onModelProblem }: { item: InboxItem; canDraft: boolean; isModelBroken: boolean; onChanged: () => void; onDismiss: () => void; onModelProblem: () => void }) {
  return (
    <li>
      {item.your_text && (
        <p className={`truncate px-4 pt-3 text-sm ${muted}`}>
          On your post: <span>{item.your_text}</span>
        </p>
      )}
      <XPostCard handle={item.handle} name={item.author_name ?? undefined} avatarUrl={item.avatar_url} postedAt={item.posted_at} text={item.text} media={item.media} url={item.url}>
        <ReplyBox item={inboxAsQueueItem(item)} canDraft={canDraft} autoDraft={!isModelBroken} skipHasUndo onModelProblem={onModelProblem} openDraft={() => inboxApi().openDraft(item)} onDismiss={onDismiss} onChanged={onChanged} />
      </XPostCard>
    </li>
  );
}

function SkippedRow({ item, onUndo }: { item: InboxItem; onUndo: () => void }) {
  return (
    <li className="flex items-center justify-between gap-3 px-4 py-3">
      <p role="status" className={`min-w-0 truncate text-sm ${muted}`}>
        Skipped {item.author_name ?? `@${item.handle}`}.
      </p>
      <button type="button" className={btn} onClick={onUndo}>
        Undo
      </button>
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
  const lastLook = useRef(0);
  const checkForNew = useCallback(async () => {
    if (Date.now() - lastLook.current < LOOK_AGAIN_AFTER_MS) return;
    setLooking(true);
    try {
      const count = await inboxApi().check();
      lastLook.current = Date.now();
      if (count > 0) await reload();
    } finally {
      setLooking(false);
    }
  }, [reload]);
  const checked = useLoaded(checkForNew, CHECK_EVENTS);
  const completion = useLoaded(loadCompletion);
  const [skippedId, setSkippedId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const canDraft = completion.value?.drafting ?? false;
  const modelProblem = completion.value?.drafting_problem ?? null;

  const inPlace = useSteadyOrder(items.value ?? [], idOf);

  if (!items.value) return <NotRead what="your replies" {...items} />;
  const answered = items.value.filter((item) => item.status === "replied");
  const waiting = inPlace.filter((item) => item.status === "waiting");
  const rows = inPlace.filter(({ id, status }) => status === "waiting" || (status === "dismissed" && id === skippedId));
  const change = (work: Promise<void>, id: string) =>
    void work
      .then(() => {
        setError(null);
        setSkippedId(id);
        return reload();
      })
      .catch((e) => setError(errorText(e)));

  return (
    <div role="tabpanel" aria-label="Replies" className="space-y-6">
      {completion.value && !canDraft && <InlineModelGuard compact taskType="reply_drafting" onAssigned={completion.reload} onGoToSettings={() => go({ section: "settings", tab: "models" })} />}
      {canDraft && modelProblem && <ModelProblemNotice problem={modelProblem} go={go} onChecked={completion.reload} />}
      {items.error && <ReadFailure what="your replies" error={items.error} reload={reload} />}
      {error && (
        <p role="alert" className={`text-sm ${danger}`}>
          {error}
        </p>
      )}
      {rows.length > 0 && (
        <ul ref={ignoreClicksAfterAMove} aria-label="Waiting" className={list}>
          {rows.map((item) =>
            item.status === "waiting" ? (
              <WaitingCard key={item.id} item={item} canDraft={canDraft} isModelBroken={modelProblem !== null} onModelProblem={() => void completion.reload()} onChanged={() => void reload()} onDismiss={() => change(inboxApi().dismiss(item.id), item.id)} />
            ) : (
              <SkippedRow key={item.id} item={item} onUndo={() => change(inboxApi().restore(item.id), item.id)} />
            ),
          )}
        </ul>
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
      {checked.error && !isLooking && (
        <ActionNotice
          tone="error"
          action={
            <button type="button" className={btn} onClick={() => void checked.reload()}>
              Try again
            </button>
          }
        >
          {checked.error}
        </ActionNotice>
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
