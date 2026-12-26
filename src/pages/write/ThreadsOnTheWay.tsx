import { useState } from "react";
import { btn, danger, link, muted, subTitle } from "../../components/ui";
import { creatorApi } from "../../lib/creatorApi";
import { errorText } from "../../lib/errors";
import { goesOutNow, partWords, THREAD_EVENT, type ThreadProgress } from "../../lib/threadProgress";
import type { PostQueueItem } from "../../lib/types";
import { useLoaded, type Loaded } from "../../lib/useLoaded";

const EVENTS = [THREAD_EVENT, "publish:update"];
const loadThreads = () => creatorApi().threadProgress();

export const useThreads = () => useLoaded(loadThreads, EVENTS);

export async function loadQueueToPost(): Promise<PostQueueItem[]> {
  const [items, threads] = await Promise.all([creatorApi().queueList(), loadThreads()]);
  const onTheWay = new Set(threads.filter(goesOutNow).flatMap(({ parts }) => parts.map(({ draft_id }) => draft_id)));
  return items.filter(({ draft_id }) => !onTheWay.has(draft_id));
}

function ThreadOnTheWay({ thread, onStop }: { thread: ThreadProgress; onStop: () => void }) {
  const onX = thread.parts.filter(({ state }) => state.kind === "on_x").length;
  const isWaiting = thread.parts.some(({ state }) => state.kind === "waits");
  return (
    <section aria-label="Your thread goes out" className="space-y-2 rounded-2xl border border-zinc-200 px-5 py-4 dark:border-zinc-800">
      <div className="flex items-center justify-between gap-4">
        <p role="status" className={subTitle}>{`Your thread goes out: ${onX} of ${thread.parts.length} parts on X`}</p>
        {isWaiting && (
          <button type="button" className={btn} onClick={onStop}>
            Stop the rest
          </button>
        )}
      </div>
      <ol className="space-y-1 text-sm">
        {thread.parts.map(({ draft_id, state }, index) => (
          <li key={draft_id} className="flex gap-3">
            <span className={`w-12 shrink-0 ${muted}`}>{`Part ${index + 1}`}</span>
            <span className="min-w-0">
              {partWords(state)}
              {state.kind === "on_x" && state.url && (
                <>
                  {" · "}
                  <a className={link} href={state.url} target="_blank" rel="noreferrer">
                    View on X
                  </a>
                </>
              )}
            </span>
          </li>
        ))}
      </ol>
    </section>
  );
}

export function ThreadsOnTheWay({ threads }: { threads: Loaded<ThreadProgress[]> }) {
  const [error, setError] = useState<string | null>(null);
  const stop = ({ parts }: ThreadProgress) => {
    setError(null);
    void creatorApi()
      .stopThread(parts[0].draft_id)
      .then(threads.reload)
      .catch((e) => setError(errorText(e)));
  };
  return (
    <>
      {error && (
        <p role="alert" className={`text-sm ${danger}`}>
          {error}
        </p>
      )}
      {threads.value?.filter(goesOutNow).map((thread) => (
        <ThreadOnTheWay key={thread.parts[0].draft_id} thread={thread} onStop={() => stop(thread)} />
      ))}
    </>
  );
}
