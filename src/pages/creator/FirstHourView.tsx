import { useCallback, useEffect, useState } from "react";
import { InlineModelGuard } from "../../components/InlineModelGuard";
import { btn, btnGhost, field, LoadingBlock, muted } from "../../components/ui";
import { XPostCard } from "../../components/XPostCard";
import { listen } from "../../lib/api";
import { xPostUrl } from "../../lib/creator";
import { ago, HOT_MINUTES, minutesSince, replyAsQueueItem, type FirstHourPost, type ReplyRow } from "../../lib/growth";
import { growthApi } from "../../lib/growthApi";
import { p3 } from "../../phase3/api";
import { ReplyBox } from "../../phase3/ReplyBox";

const CHECK_EVERY_MS = 60_000;
const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

function answered(r: ReplyRow): boolean {
  return r.draft_status === "published";
}

function sending(r: ReplyRow): boolean {
  return r.draft_status === "queued_for_publish" || r.draft_status === "publishing";
}

function PostHeader({ p, now }: { p: FirstHourPost; now: number }) {
  const age = minutesSince(p.post.published_at, now);
  const hot = p.phase === "hot";
  const left = Math.max(0, HOT_MINUTES - age);
  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between gap-3 text-sm">
        <span>
          Your post <span className={muted}>· {ago(p.post.published_at, now)}</span>
        </span>
        <span className={muted}>{hot ? `${left} min left in the first hour` : "Earlier today"}</span>
      </div>
      {hot && (
        <div className="h-px w-full bg-zinc-200 dark:bg-zinc-800" aria-hidden="true">
          <div className="h-px bg-zinc-950 dark:bg-zinc-100" style={{ width: `${Math.min(100, (age / HOT_MINUTES) * 100)}%` }} />
        </div>
      )}
      {p.post.text && <p className={`line-clamp-2 text-sm ${muted}`}>{p.post.text}</p>}
      <div className={`flex items-center justify-between text-xs ${muted}`}>
        <span>{p.post.check_error ? "Couldn't read replies right now." : p.waiting > 0 ? `${p.waiting} ${p.waiting === 1 ? "reply" : "replies"} waiting` : p.replies.length ? "All caught up." : hot ? "No replies yet. Checking every minute." : "No replies."}</span>
        <a className="underline" href={xPostUrl(p.post.handle, p.post.platform_post_id)} target="_blank" rel="noreferrer">
          View on X ↗
        </a>
      </div>
    </div>
  );
}

function Replies({ p, canDraft, onChanged }: { p: FirstHourPost; canDraft: boolean; onChanged: () => void }) {
  const g = growthApi();
  const open = p.replies.filter((r) => !r.skipped && !answered(r) && !sending(r));
  const done = p.replies.filter(answered);
  const skipped = p.replies.filter((r) => r.skipped && !answered(r));
  const skip = (r: ReplyRow, v: boolean) => void g.skipReply(r.observed_id, v).then(onChanged);
  return (
    <>
      <ul className="divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
        {open.map((r) => (
          <li key={r.reply_id}>
            <XPostCard
              handle={r.handle}
              name={r.author_name || undefined}
              avatarUrl={r.avatar_url}
              postedAt={r.posted_at}
              text={r.text}
              media={r.media}
              url={xPostUrl(r.handle, r.platform_post_id)}
              metrics={{ replies: 0, reposts: 0, likes: r.likes, bookmarks: 0, views: null }}
              signal={[r.question ? "asked a question" : null, r.likes ? `${r.likes} likes` : null].filter(Boolean).join(" · ") || null}
              compact
            >
              <ReplyBox item={replyAsQueueItem(r)} canDraft={canDraft} autoDraft={r.auto_draft} openDraft={() => g.openReplyDraft(r.observed_id)} onDismiss={() => skip(r, true)} onChanged={onChanged} />
            </XPostCard>
          </li>
        ))}
        {done.map((r) => (
          <li key={r.reply_id} className={`flex items-center justify-between gap-3 py-3 text-sm ${muted}`}>
            <span className="min-w-0 truncate">
              {r.author_name || r.handle} <span className="opacity-70">@{r.handle}</span> · Replied
            </span>
            {r.draft_published_url && (
              <a className="shrink-0 underline" href={r.draft_published_url} target="_blank" rel="noreferrer">
                View on X ↗
              </a>
            )}
          </li>
        ))}
      </ul>
      {skipped.length > 0 && (
        <details className="pt-2">
          <summary className={`cursor-pointer list-none text-sm ${muted}`}>▸ Skipped ({skipped.length})</summary>
          <ul className="mt-2 space-y-1 text-sm">
            {skipped.map((r) => (
              <li key={r.reply_id} className="flex items-center justify-between gap-3">
                <span className={`min-w-0 truncate ${muted}`}>
                  @{r.handle}: {r.text}
                </span>
                <button type="button" className={btnGhost} onClick={() => skip(r, false)}>
                  Undo
                </button>
              </li>
            ))}
          </ul>
        </details>
      )}
    </>
  );
}

function WatchPost({ onAdded }: { onAdded: () => void }) {
  const [open, setOpen] = useState(false);
  const [url, setUrl] = useState("");
  const [error, setError] = useState<string | null>(null);
  if (!open)
    return (
      <button type="button" className={btnGhost} onClick={() => setOpen(true)}>
        Watch a post
      </button>
    );
  return (
    <form
      className="flex flex-wrap items-center gap-2"
      onSubmit={(e) => {
        e.preventDefault();
        setError(null);
        growthApi()
          .watchLink(url.trim())
          .then(() => {
            setUrl("");
            setOpen(false);
            onAdded();
          })
          .catch((err) => setError(message(err)));
      }}
    >
      <input aria-label="Link to your post" className={`${field} min-w-64 flex-1`} value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://x.com/you/status/…" autoFocus />
      <button type="submit" className={btn} disabled={!url.trim()}>
        Watch
      </button>
      {error && <p className="w-full text-sm text-rose-600 dark:text-rose-400">{error}</p>}
    </form>
  );
}

export function FirstHourView({ onGoToSettings }: { onGoToSettings?: () => void }) {
  const g = growthApi();
  const [posts, setPosts] = useState<FirstHourPost[] | null>(null);
  const [canDraft, setCanDraft] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [now, setNow] = useState(Date.now());

  const reload = useCallback(() => {
    g.firstHour()
      .then(setPosts)
      .catch((e) => setError(message(e)));
    setNow(Date.now());
  }, [g]);

  useEffect(() => {
    reload();
    p3.completionStatus()
      .then((c) => setCanDraft(c.drafting))
      .catch(() => undefined);
    const check = () =>
      g
        .firstHourCheck()
        .then((p) => {
          setPosts(p);
          setNow(Date.now());
        })
        .catch(() => undefined);
    const first = setTimeout(check, 3_000);
    const t = setInterval(check, CHECK_EVERY_MS);
    const off = listen("growth:first_hour", reload);
    const publishOff = listen("publish:update", reload);
    return () => {
      clearTimeout(first);
      clearInterval(t);
      void off.then((f) => f());
      void publishOff.then((f) => f());
    };
  }, [g, reload]);

  if (!posts) return <LoadingBlock label="Loading replies" />;
  const live = posts.filter((p) => p.phase !== "retired");
  const earlier = posts.filter((p) => p.phase === "retired");

  return (
    <div className="space-y-6">
      {!canDraft && <InlineModelGuard compact taskType="reply_drafting" onAssigned={() => setCanDraft(true)} onGoToSettings={onGoToSettings} />}
      {error && <p className="text-sm text-rose-600 dark:text-rose-400">{error}</p>}
      {live.length === 0 ? (
        <div className="space-y-3">
          <p className="text-sm font-medium">No fresh posts yet.</p>
          <p className={`text-sm ${muted}`}>Post from Compose and replies will show up here.</p>
          <WatchPost onAdded={reload} />
        </div>
      ) : (
        <>
          {live.map((p) => (
            <section key={p.post.id} className="space-y-3" aria-label="Your post">
              <PostHeader p={p} now={now} />
              {p.replies.length > 0 && <Replies p={p} canDraft={canDraft} onChanged={reload} />}
            </section>
          ))}
          <WatchPost onAdded={reload} />
        </>
      )}
      {earlier.length > 0 && (
        <details>
          <summary className={`cursor-pointer list-none text-sm ${muted}`}>▸ Earlier today ({earlier.length})</summary>
          <ul className="mt-2 divide-y divide-zinc-200 text-sm dark:divide-zinc-800">
            {earlier.map((p) => (
              <li key={p.post.id} className="flex items-center justify-between gap-3 py-2">
                <span className={`min-w-0 truncate ${muted}`}>{p.post.text || `Post ${p.post.platform_post_id}`}</span>
                <button type="button" className={btnGhost} onClick={() => void g.unwatchPost(p.post.id).then(reload)}>
                  Stop watching
                </button>
              </li>
            ))}
          </ul>
        </details>
      )}
    </div>
  );
}
