import { useCallback, useEffect, useState } from "react";
import { InlineModelGuard } from "../../components/InlineModelGuard";
import { btn, btnGhost, field, LoadingBlock, muted } from "../../components/ui";
import { XPostCard } from "../../components/XPostCard";
import { inTauri } from "../../lib/api";
import { xPostUrl } from "../../lib/creator";
import { creatorApi } from "../../lib/creatorApi";
import type { LibraryCandidateInput, LibraryItem, PickedItem, SearchHit } from "../../lib/growth";
import { growthApi } from "../../lib/growthApi";
import type { Generated } from "../../lib/types";
import { addKeywords } from "../../phase3/logic";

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

/** Session-only exclude chips (keywords / @people), Scout KeywordField grammar. */
export function ExcludeChips({ exclude, onChange, disabled }: { exclude: string[]; onChange: (next: string[]) => void; disabled?: boolean }) {
  const [draft, setDraft] = useState("");

  const commit = () => {
    if (!draft.trim()) return;
    onChange(addKeywords(exclude, draft));
    setDraft("");
  };

  return (
    <details className="group">
      <summary className={`cursor-pointer list-none text-sm ${muted} hover:text-zinc-950 dark:hover:text-zinc-50`}>Exclude</summary>
      <div
        className="mt-2 flex flex-wrap items-center gap-1.5 rounded-lg border border-zinc-300 px-2 py-1.5 focus-within:border-zinc-900 dark:border-zinc-700 dark:focus-within:border-zinc-300"
        data-testid="library-exclude"
      >
        {exclude.map((k) => (
          <span key={k.toLowerCase()} className="inline-flex items-center gap-1 rounded-full border border-zinc-300 py-0.5 pl-2.5 pr-1 text-sm dark:border-zinc-700">
            {k}
            <button
              type="button"
              aria-label={`Remove ${k}`}
              className={`rounded-full px-1 leading-none ${muted} hover:text-zinc-950 dark:hover:text-zinc-100`}
              disabled={disabled}
              onClick={() => onChange(exclude.filter((x) => x !== k))}
            >
              ×
            </button>
          </span>
        ))}
        <input
          aria-label="Add exclude keyword or @handle"
          value={draft}
          placeholder={exclude.length ? "Add keyword or @handle…" : "e.g. crypto, @spammer"}
          disabled={disabled}
          onChange={(e) => {
            const v = e.target.value;
            if (v.includes(",")) {
              onChange(addKeywords(exclude, v));
              setDraft("");
            } else setDraft(v);
          }}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              commit();
            } else if (e.key === "Backspace" && !draft && exclude.length) {
              onChange(exclude.slice(0, -1));
            }
          }}
          className="min-w-[8rem] flex-1 bg-transparent px-1 py-0.5 text-sm outline-none placeholder:text-zinc-400 disabled:opacity-40"
        />
      </div>
      <p className={`mt-1.5 text-xs ${muted}`}>Optional. Drops people (@handle) or keyword matches from results — session only.</p>
    </details>
  );
}

/** Maps a saved / picked / search row into `growth_library_candidate` fields. */
export function asCandidate(row: Pick<LibraryItem, "post_id" | "handle" | "text" | "metrics" | "author_name" | "avatar_url" | "posted_at"> | SearchHit): LibraryCandidateInput {
  return {
    post_id: row.post_id,
    handle: row.handle,
    text: row.text,
    metrics: row.metrics,
    author_name: row.author_name,
    avatar_url: row.avatar_url,
    posted_at: row.posted_at,
  };
}

/**
 * Growth hacking > Library.
 * Keyword / @handle search, exclude chips, Save, Rewrite → Compose, Picked for you. No auto-post.
 */
export function LibraryView({
  locked,
  onGoToSettings,
  onRewrite,
  focusPickId,
}: {
  locked: boolean;
  onGoToSettings?: () => void;
  /** Opens Compose with editable drafts from a library hit. Never posts. */
  onRewrite?: (g: Generated, label: string) => void;
  focusPickId?: string | null;
}) {
  const g = growthApi();
  const [saved, setSaved] = useState<LibraryItem[] | null>(null);
  const [filter, setFilter] = useState("");
  const [query, setQuery] = useState("");
  const [exclude, setExclude] = useState<string[]>([]);
  const [hits, setHits] = useState<SearchHit[] | null>(null);
  const [lastQuery, setLastQuery] = useState<string | null>(null);
  const [picks, setPicks] = useState<PickedItem[] | null>(null);
  const [pickNote, setPickNote] = useState<string | null>(null);
  const [usedAi, setUsedAi] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const loadSaved = useCallback(async () => {
    setSaved(await g.libraryList(filter.trim() || undefined));
  }, [g, filter]);

  const loadPicks = useCallback(async (refresh = false) => {
    const r = await g.libraryPicked(refresh);
    setPicks(r.picks);
    setPickNote(r.message);
    setUsedAi(r.used_ai);
  }, [g]);

  useEffect(() => {
    loadSaved().catch((e) => setError(message(e)));
  }, [loadSaved]);

  useEffect(() => {
    loadPicks()
      .then(() => {
        if (focusPickId) document.getElementById(`pick-${focusPickId}`)?.scrollIntoView({ block: "nearest" });
      })
      .catch(() => undefined);
  }, [loadPicks, focusPickId]);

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
      const r = await g.librarySearch(query, exclude);
      setLastQuery(r.query);
      setHits(r.hits);
      await loadSaved();
      if (!inTauri() && r.hits.length > 0) {
        const capi = creatorApi();
        const known = new Set((await capi.candidates("pending")).concat(await capi.candidates("extracted")).map((c) => c.platform_post_id));
        for (const h of r.hits) {
          if (known.has(h.post_id)) continue;
          await capi.addPost({
            url: `https://x.com/${h.handle}/status/${h.post_id}`,
            text: h.text,
            likes: h.metrics.likes,
            reposts: h.metrics.reposts,
            replies: h.metrics.replies,
            bookmarks: h.metrics.bookmarks,
            views: h.metrics.views,
            author_followers: null,
          });
        }
        await capi.extractPending();
      }
      if (r.message) setNote(r.message);
      else if (r.hits.length === 0) setNote("Nothing strong enough showed up. Try another keyword or @handle.");
    });

  const refreshPicks = () =>
    run("picks", async () => {
      await loadPicks(true);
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
      await loadPicks().catch(() => undefined);
      setNote("Saved to your library.");
    });

  const remove = (id: string) =>
    run(`rm-${id}`, async () => {
      const postId = saved?.find((s) => s.id === id)?.post_id;
      await g.libraryUnsave(id);
      await loadSaved();
      if (postId) setHits((cur) => cur?.map((x) => (x.post_id === postId ? { ...x, saved: false } : x)) ?? null);
      setPicks((cur) => cur?.filter((p) => p.id !== id) ?? null);
    });

  const rewrite = (key: string, row: LibraryCandidateInput, handle: string) =>
    run(key, async () => {
      if (!onRewrite) return;
      const id = await g.libraryCandidate(row);
      onRewrite(await creatorApi().variation(id), `Rewrite of @${handle}`);
    });

  return (
    <div className="space-y-6">
      <form
        className="space-y-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (!query.trim() || busy || locked) return;
          void search();
        }}
      >
        <div className="flex flex-wrap items-center gap-2">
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
        </div>
        <ExcludeChips exclude={exclude} onChange={setExclude} disabled={busy !== null || locked} />
        <p className={`text-xs ${muted}`}>Save and Rewrite never post — Rewrite opens Compose with editable drafts.</p>
      </form>
      {error && <p className="text-sm text-rose-600 dark:text-rose-400">{error}</p>}
      {note && <p className={`text-sm ${muted}`} aria-live="polite">{note}</p>}

      <section aria-label="Picked for you" className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-sm font-medium">
            Picked for you
            <span className={`ml-2 font-normal ${muted}`}>{picks ? picks.length : ""}</span>
          </h3>
          <button type="button" className={`text-sm ${muted} hover:text-zinc-950 disabled:opacity-40 dark:hover:text-zinc-50`} disabled={busy !== null || locked} onClick={() => void refreshPicks()}>
            {busy === "picks" ? "Refreshing…" : "Refresh picks"}
          </button>
        </div>
        <InlineModelGuard compact taskType="format_extraction" onGoToSettings={onGoToSettings} onAssigned={() => undefined} />
        {picks && picks.length > 0 && (
          <p className={`text-xs ${muted}`}>
            {usedAi ? "AI-ranked from your niches, What worked, and saved library." : "From your niches and What worked — on demand, never auto-posts."}
          </p>
        )}
        {pickNote && picks && picks.length > 0 && <p className={`text-sm ${muted}`}>{pickNote}</p>}
        {!picks ? (
          <LoadingBlock label="Loading picks" />
        ) : picks.length === 0 ? (
          <p className={`text-sm ${muted}`}>{pickNote || "Nothing to pick yet. Search and Save a few posts first."}</p>
        ) : (
          <ul className="divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
            {picks.map((p) => (
              <li key={p.id} id={`pick-${p.id}`} className={focusPickId === p.id ? "border-l-2 border-zinc-950 pl-3 dark:border-zinc-100" : undefined}>
                <XPostCard
                  handle={p.handle}
                  name={p.author_name || undefined}
                  avatarUrl={p.avatar_url}
                  postedAt={p.posted_at}
                  text={p.text}
                  url={xPostUrl(p.handle, p.post_id)}
                  metrics={p.metrics}
                  signal={p.reason}
                  compact
                >
                  <div className={`flex flex-wrap items-center gap-x-3 gap-y-1 text-sm ${muted}`}>
                    {onRewrite && (
                      <button
                        type="button"
                        className={`font-medium text-zinc-950 dark:text-zinc-50 ${link}`}
                        disabled={busy !== null || locked}
                        onClick={() => void rewrite(`rw-${p.id}`, asCandidate(p), p.handle)}
                      >
                        {busy === `rw-${p.id}` ? "Rewriting…" : "Rewrite →"}
                      </button>
                    )}
                    <button type="button" className={link} disabled={busy !== null} onClick={() => void remove(p.id)}>
                      {busy === `rm-${p.id}` ? "Removing…" : "Remove"}
                    </button>
                  </div>
                </XPostCard>
              </li>
            ))}
          </ul>
        )}
      </section>

      {hits && (
        <section aria-label="Search results" className="space-y-3">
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
                      {onRewrite && (
                        <button
                          type="button"
                          className={`font-medium text-zinc-950 dark:text-zinc-50 ${link}`}
                          disabled={busy !== null || locked}
                          onClick={() => void rewrite(`rw-hit-${h.post_id}`, asCandidate(h), h.handle)}
                        >
                          {busy === `rw-hit-${h.post_id}` ? "Rewriting…" : "Rewrite →"}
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

      <section aria-label="Saved library" className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-sm font-medium">
            Saved
            <span className={`ml-2 font-normal ${muted}`}>{saved ? saved.length : ""}</span>
          </h3>
          {saved && saved.length > 0 && (
            <input
              aria-label="Filter saved"
              className={`${field} w-48`}
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              placeholder="Filter saved…"
            />
          )}
        </div>
        {!saved ? (
          <LoadingBlock label="Loading library" />
        ) : saved.length === 0 ? (
          <p className={`text-sm ${muted}`}>Nothing saved yet. Search a keyword or @handle, then Save posts you want as Compose fodder.</p>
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
                    {onRewrite && (
                      <button
                        type="button"
                        className={`font-medium text-zinc-950 dark:text-zinc-50 ${link}`}
                        disabled={busy !== null || locked}
                        onClick={() => void rewrite(`rw-${item.id}`, asCandidate(item), item.handle)}
                      >
                        {busy === `rw-${item.id}` ? "Rewriting…" : "Rewrite →"}
                      </button>
                    )}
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
