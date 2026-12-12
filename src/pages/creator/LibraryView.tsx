import { useCallback, useEffect, useState } from "react";
import { btn, btnGhost, EmptyBlock, field, LoadingBlock, muted } from "../../components/ui";
import { XPostCard } from "../../components/XPostCard";
import { xPostUrl } from "../../lib/creator";
import { growthApi, type LibraryItem, type SearchHit } from "../../lib/growth";

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const link = "hover:text-zinc-950 disabled:opacity-40 dark:hover:text-zinc-50";

/** Quiet signal already computed on the backend (views · eng · weighted). */
export function librarySignal(hit: Pick<SearchHit, "signal"> | Pick<LibraryItem, "metrics">): string {
  if ("signal" in hit && typeof hit.signal === "string") return hit.signal;
  const m = "metrics" in hit ? hit.metrics : null;
  if (!m) return "";
  const parts: string[] = [];
  if (m.views != null && m.views > 0) parts.push(`${compact(m.views)} views`);
  if (m.likes) parts.push(`${compact(m.likes)} likes`);
  return parts.join(" · ");
}

function compact(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(n >= 10_000_000 ? 0 : 1).replace(/\.0$/, "")}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(n >= 10_000 ? 0 : 1).replace(/\.0$/, "")}K`;
  return String(n);
}

/**
 * Growth hacking > Library (Viral Tweets Library PR1).
 * Keyword / @handle search, Save, View on X. No auto-post; exclude chips / picked-for-you are PR2.
 */
export function LibraryView({ locked }: { locked: boolean }) {
  const g = growthApi();
  const [saved, setSaved] = useState<LibraryItem[] | null>(null);
  const [filter, setFilter] = useState("");
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<SearchHit[] | null>(null);
  const [lastQuery, setLastQuery] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const loadSaved = useCallback(async () => {
    setSaved(await g.libraryList(filter.trim() || undefined));
  }, [g, filter]);

  useEffect(() => {
    loadSaved().catch((e) => setError(message(e)));
  }, [loadSaved]);

  const run = async (label: string, fn: () => Promise<void>) => {
    setBusy(label);
    setError(null);
    setNote(null);
    try {
      await fn();
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(null);
    }
  };

  const search = () =>
    run("search", async () => {
      const r = await g.librarySearch(query);
      setLastQuery(r.query);
      setHits(r.hits);
      if (r.message) setNote(r.message);
      else if (r.hits.length === 0) setNote("Nothing strong enough showed up. Try another keyword or @handle.");
    });

  const saveHit = (h: SearchHit) =>
    run(`save-${h.post_id}`, async () => {
      await g.librarySave({
        post_id: h.post_id,
        handle: h.handle,
        text: h.text,
        metrics: h.metrics,
        source_query: lastQuery ?? query,
        author_name: h.author_name,
        avatar_url: h.avatar_url,
        posted_at: h.posted_at,
      });
      setHits((cur) => cur?.map((x) => (x.post_id === h.post_id ? { ...x, saved: true } : x)) ?? null);
      await loadSaved();
      setNote("Saved to your library.");
    });

  const remove = (id: string) =>
    run(`rm-${id}`, async () => {
      const postId = saved?.find((s) => s.id === id)?.post_id;
      await g.libraryUnsave(id);
      await loadSaved();
      if (postId) setHits((cur) => cur?.map((x) => (x.post_id === postId ? { ...x, saved: false } : x)) ?? null);
    });

  return (
    <div className="space-y-5">
      <form
        className="flex flex-wrap items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (!query.trim() || busy || locked) return;
          void search();
        }}
      >
        <input
          aria-label="Keyword or @handle"
          className={`${field} min-w-[16rem] flex-1`}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="keyword or @handle"
          disabled={busy !== null || locked}
        />
        <button type="submit" className={btn} disabled={!query.trim() || busy !== null || locked}>
          {busy === "search" ? "Searching…" : "Search"}
        </button>
      </form>
      <p className={`text-xs ${muted}`}>Reads X on the background browser (budgeted). Saving never posts — open Compose when you want to rewrite.</p>
      {error && <p className="text-sm text-rose-600 dark:text-rose-400">{error}</p>}
      {note && <p className={`text-sm ${muted}`} aria-live="polite">{note}</p>}

      {hits && (
        <section aria-label="Search results" className="space-y-2">
          <h3 className="text-sm font-medium">
            Results{lastQuery ? ` for ${lastQuery}` : ""}
            <span className={`ml-2 font-normal ${muted}`}>{hits.length}</span>
          </h3>
          {hits.length === 0 ? (
            <p className={`py-4 text-sm ${muted}`}>No posts to show.</p>
          ) : (
            <ul className="divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
              {hits.map((h) => (
                <li key={h.post_id}>
                  <XPostCard
                    handle={h.handle}
                    name={h.author_name || undefined}
                    avatarUrl={h.avatar_url}
                    postedAt={h.posted_at}
                    text={h.text}
                    url={xPostUrl(h.handle, h.post_id)}
                    metrics={h.metrics}
                    signal={h.signal}
                    compact
                  >
                    <div className={`flex flex-wrap items-center gap-x-3 gap-y-1 text-sm ${muted}`}>
                      {h.saved ? (
                        <span>Saved</span>
                      ) : (
                        <button type="button" className={`font-medium text-zinc-950 dark:text-zinc-50 ${link}`} disabled={busy !== null || locked} onClick={() => void saveHit(h)}>
                          {busy === `save-${h.post_id}` ? "Saving…" : "Save"}
                        </button>
                      )}
                    </div>
                  </XPostCard>
                </li>
              ))}
            </ul>
          )}
        </section>
      )}

      <section aria-label="Saved library" className="space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-sm font-medium">
            Saved
            <span className={`ml-2 font-normal ${muted}`}>{saved ? saved.length : ""}</span>
          </h3>
          <input
            aria-label="Filter saved"
            className={`${field} w-48`}
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder="Filter saved…"
          />
        </div>
        {!saved ? (
          <LoadingBlock label="Loading library" />
        ) : saved.length === 0 ? (
          <EmptyBlock title="Nothing saved yet">Search a keyword or @handle, then Save posts you want as Compose fodder.</EmptyBlock>
        ) : (
          <ul className="divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
            {saved.map((item) => (
              <li key={item.id}>
                <XPostCard
                  handle={item.handle}
                  name={item.author_name || undefined}
                  avatarUrl={item.avatar_url}
                  postedAt={item.posted_at}
                  text={item.text}
                  url={xPostUrl(item.handle, item.post_id)}
                  metrics={item.metrics}
                  signal={[librarySignal(item), item.source_query ? `from ${item.source_query}` : "", item.niches.length ? item.niches.join(", ") : ""].filter(Boolean).join(" · ")}
                  compact
                >
                  <div className={`flex flex-wrap items-center gap-x-3 gap-y-1 text-sm ${muted}`}>
                    <button type="button" className={link} disabled={busy !== null} onClick={() => void remove(item.id)}>
                      {busy === `rm-${item.id}` ? "Removing…" : "Remove"}
                    </button>
                  </div>
                </XPostCard>
              </li>
            ))}
          </ul>
        )}
        {saved && saved.length > 0 && filter.trim() && (
          <button type="button" className={btnGhost} onClick={() => setFilter("")}>
            Clear filter
          </button>
        )}
      </section>
    </div>
  );
}
