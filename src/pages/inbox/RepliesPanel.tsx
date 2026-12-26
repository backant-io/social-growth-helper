import { useCallback, useState } from "react";
import { ModelProblemNotice } from "../../components/ModelProblemNotice";
import { NotRead, ReadFailure } from "../../components/ReadFailure";
import { InlineModelGuard } from "../../components/InlineModelGuard";
import { ActionNotice, btn, danger, Disclosure, EmptyBlock, link, list, muted } from "../../components/ui";
import { XPostCard } from "../../components/XPostCard";
import { errorText } from "../../lib/errors";
import { inboxApi, inboxAsQueueItem, type InboxItem } from "../../lib/inboxApi";
import type { Go } from "../../lib/place";
import { useLoaded } from "../../lib/useLoaded";
import { p3 } from "../../phase3/api";
import { ReplyBox } from "../../phase3/ReplyBox";

const EVENTS = ["publish:update", "growth:first_hour", "inbox:updated"];
const loadItems = () => inboxApi().list();
const loadCompletion = () => p3.completionStatus();

function WaitingCard({ item, canDraft, isModelBroken, onChanged, onDismiss, onModelProblem }: { item: InboxItem; canDraft: boolean; isModelBroken: boolean; onChanged: () => void; onDismiss: () => void; onModelProblem: () => void }) {
  return (
    <li>
      {item.your_text && (
        <p className={`truncate px-4 pt-3 text-sm ${muted}`}>
          On your post: <span>{item.your_text}</span>
        </p>
      )}
      <XPostCard handle={item.handle} name={item.author_name ?? undefined} avatarUrl={item.avatar_url} postedAt={item.posted_at} text={item.text} url={item.url}>
        <ReplyBox item={inboxAsQueueItem(item)} canDraft={canDraft} autoDraft={!isModelBroken} onModelProblem={onModelProblem} openDraft={() => inboxApi().openDraft(item)} onDismiss={onDismiss} onChanged={onChanged} />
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
  const checkForNew = useCallback(async () => {
    const count = await inboxApi().check();
    if (count > 0) await reload();
    return count;
  }, [reload]);
  const checked = useLoaded(checkForNew);
  const completion = useLoaded(loadCompletion);
  const [error, setError] = useState<string | null>(null);
  const canDraft = completion.value?.drafting ?? false;
  const modelProblem = completion.value?.drafting_problem ?? null;

  if (!items.value) return <NotRead what="your replies" {...items} />;
  const waiting = items.value.filter((item) => item.status === "waiting");
  const answered = items.value.filter((item) => item.status === "replied");
  const dismiss = (item: InboxItem) =>
    void inboxApi()
      .dismiss(item.id)
      .then(reload)
      .catch((e) => setError(errorText(e)));

  return (
    <div role="tabpanel" aria-label="Replies" className="space-y-6">
      {completion.value && !canDraft && <InlineModelGuard compact taskType="reply_drafting" onAssigned={completion.reload} onGoToSettings={() => go({ section: "settings", tab: "models" })} />}
      {canDraft && modelProblem && <ModelProblemNotice problem={modelProblem} go={go} onChecked={completion.reload} />}
      {items.error && <ReadFailure what="your replies" error={items.error} reload={reload} />}
      {checked.error && (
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
      {error && (
        <p role="alert" className={`text-sm ${danger}`}>
          {error}
        </p>
      )}
      {waiting.length === 0 ? (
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
      ) : (
        <ul aria-label="Waiting" className={list}>
          {waiting.map((item) => (
            <WaitingCard key={item.id} item={item} canDraft={canDraft} isModelBroken={modelProblem !== null} onModelProblem={() => void completion.reload()} onChanged={() => void reload()} onDismiss={() => dismiss(item)} />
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
