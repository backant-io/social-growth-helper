import { useCallback, useState } from "react";
import { btn, btnGhost, btnPrimary, danger, EmptyBlock, list, LoadingBlock, muted } from "../../components/ui";
import { XPostCard } from "../../components/XPostCard";
import { candidateInsights, xPostUrl } from "../../lib/creator";
import { creatorApi } from "../../lib/creatorApi";
import { errorText } from "../../lib/errors";
import type { BatchSummary, FormatCandidate, FormatRecord } from "../../lib/types";
import { useLoaded } from "../../lib/useLoaded";
import type { StartFromPost } from "../write/compose";

const SHOWN = 10;

const SIGNAL_WORD: Record<string, string> = { Reach: "reach", Engagement: "engagement", "Saves per like": "saves" };

export function viralSignal(c: Pick<FormatCandidate, "metrics" | "author_followers" | "virality_score">): string {
  return candidateInsights(c)
    .map((i) => (i.label === "Virality" ? `Virality ${i.value}` : `${i.value.replace(" followers", "")} ${SIGNAL_WORD[i.label] ?? i.label.toLowerCase()}`))
    .join(" · ");
}

export function templatesLine({ created, merged, stopped_reason }: BatchSummary): string {
  if (stopped_reason) return stopped_reason;
  if (created + merged === 0) return "No new template in these posts.";
  const known = merged > 0 ? `, ${merged} matched ones you have` : "";
  return `${created} new ${created === 1 ? "template" : "templates"}${known}.`;
}

interface ViralPosts {
  posts: FormatCandidate[];
  formats: FormatRecord[];
}

async function loadViralPosts(): Promise<ViralPosts> {
  const api = creatorApi();
  const [waiting, learned, formats] = await Promise.all([api.candidates("pending"), api.candidates("extracted"), api.formats("working", true)]);
  return { posts: [...waiting, ...learned].sort((a, b) => b.virality_score - a.virality_score), formats };
}

export function ViralPostsView({ onStart }: { onStart: StartFromPost }) {
  const viral = useLoaded(loadViralPosts);
  const [shownCount, setShownCount] = useState(SHOWN);
  const [busy, setBusy] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const { reload } = viral;

  const run = useCallback(
    async (label: string, work: () => Promise<string | null>) => {
      setBusy(label);
      setError(null);
      setNote(null);
      try {
        const result = await work();
        await reload();
        setNote(result);
      } catch (e) {
        setError(errorText(e));
      } finally {
        setBusy(null);
      }
    },
    [reload],
  );
  const find = () => void run("find", async () => (await creatorApi().findViral()).message);
  const learn = () => void run("templates", async () => templatesLine(await creatorApi().extractPending()));

  if (!viral.value) return viral.error ? <p className={`text-sm ${danger}`}>{viral.error}</p> : <LoadingBlock label="Loading viral posts" />;
  const { posts, formats } = viral.value;
  const waiting = posts.filter((post) => post.status === "pending").length;
  const templateOf = (post: FormatCandidate) => formats.find((format) => format.id === post.format_id)?.name;
  const findButton = (
    <button type="button" className={btnPrimary} disabled={busy !== null} onClick={find}>
      {busy === "find" ? "Looking on X…" : "Find viral posts"}
    </button>
  );

  return (
    <div role="tabpanel" aria-label="Viral posts" className="space-y-4">
      {posts.length > 0 && (
        <div className="flex flex-wrap items-center gap-2">
          {findButton}
          {waiting > 0 && (
            <button type="button" className={btn} disabled={busy !== null} onClick={learn}>
              {busy === "templates" ? "Making templates…" : "Make templates from these"}
            </button>
          )}
        </div>
      )}
      {error && (
        <p role="alert" className={`text-sm ${danger}`}>
          {error}
        </p>
      )}
      {note && (
        <p role="status" className="text-sm">
          {note}
        </p>
      )}
      {posts.length === 0 ? (
        <EmptyBlock title="No viral posts yet" action={findButton}>
          The app looks for posts in your topics that do much better than usual.
        </EmptyBlock>
      ) : (
        <ul className={list}>
          {posts.slice(0, shownCount).map((post) => (
            <li key={post.id}>
              <XPostCard
                handle={post.author_handle}
                name={post.author_name || undefined}
                avatarUrl={post.avatar_url}
                postedAt={post.posted_at}
                text={post.text}
                media={post.media}
                url={xPostUrl(post.author_handle, post.platform_post_id)}
                metrics={post.metrics}
                signal={viralSignal(post)}
                signalTitle={post.reasons.join(". ")}
                compact
              >
                <div className="flex flex-wrap items-center gap-1">
                  <button type="button" className={btn} disabled={busy !== null} onClick={() => onStart({ handle: post.author_handle, text: post.text }, async () => post.id)}>
                    Write from this
                  </button>
                  {post.status === "pending" ? (
                    <button type="button" className={btnGhost} disabled={busy !== null} onClick={() => void run(post.id, async () => `New template: ${(await creatorApi().extract(post.id)).format.name}`)}>
                      {busy === post.id ? "Making a template…" : "Make a template"}
                    </button>
                  ) : (
                    templateOf(post) && <span className={`px-3 text-sm ${muted}`}>Template: {templateOf(post)}</span>
                  )}
                  <button type="button" className={btnGhost} disabled={busy !== null} onClick={() => void run(`hide-${post.id}`, async () => (await creatorApi().dismissCandidate(post.id), null))}>
                    Hide
                  </button>
                </div>
              </XPostCard>
            </li>
          ))}
        </ul>
      )}
      {posts.length > shownCount && (
        <button type="button" className={btnGhost} onClick={() => setShownCount((n) => n + SHOWN)}>
          Show more
        </button>
      )}
    </div>
  );
}
