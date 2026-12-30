import { useState, type ReactNode } from "react";
import { NotRead, ReadFailure } from "../../components/ReadFailure";
import { btn, btnGhost, danger, EmptyBlock, field, list, muted } from "../../components/ui";
import { XPostCard } from "../../components/XPostCard";
import { xPostUrl } from "../../lib/creator";
import { errorText } from "../../lib/errors";
import type { LibraryCandidateInput, LibraryItem, LibrarySearchResult, SearchHit } from "../../lib/growth";
import { growthApi } from "../../lib/growthApi";
import { useLoaded } from "../../lib/useLoaded";
import { addKeywords } from "../../phase3/logic";
import type { StartFromPost } from "../write/compose";

export function ExcludeChips({ exclude, onChange, disabled }: { exclude: string[]; onChange: (next: string[]) => void; disabled?: boolean }) {
  const [draft, setDraft] = useState("");

  const commit = () => {
    if (!draft.trim()) return;
    onChange(addKeywords(exclude, draft));
    setDraft("");
  };

  return (
    <details className="group">
      <summary className={`cursor-pointer list-none text-sm ${muted} hover:text-zinc-950 dark:hover:text-zinc-50`}>Leave out</summary>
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
          aria-label="Leave out a word or @handle"
          value={draft}
          placeholder={exclude.length ? "Word or @handle" : "e.g. crypto, @spammer"}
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
      <p className={`mt-1.5 text-xs ${muted}`}>Leaves out these people and words in this search.</p>
    </details>
  );
}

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

type LibraryPost = SearchHit | LibraryItem;

const loadSaved = () => growthApi().libraryList();
const loadPicks = () => growthApi().libraryPicked();

function PostRow({ post, signal, isBusy, onStart, children }: { post: LibraryPost; signal?: string; isBusy: boolean; onStart: StartFromPost; children: ReactNode }) {
  return (
    <li>
      <XPostCard handle={post.handle} name={post.author_name || undefined} avatarUrl={post.avatar_url} postedAt={post.posted_at} text={post.text} url={xPostUrl(post.handle, post.post_id)} metrics={post.metrics} signal={signal} compact>
        <div className="flex flex-wrap items-center gap-1">
          <button type="button" className={btn} disabled={isBusy} onClick={() => onStart({ handle: post.handle, text: post.text }, () => growthApi().libraryCandidate(asCandidate(post)))}>
            Write from this
          </button>
          {children}
        </div>
      </XPostCard>
    </li>
  );
}

function PostList({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section aria-label={title} className="space-y-2">
      <h2 className="text-base font-semibold">{title}</h2>
      <ul className={list}>{children}</ul>
    </section>
  );
}

export function LibraryView({ onStart }: { onStart: StartFromPost }) {
  const saved = useLoaded(loadSaved);
  const picks = useLoaded(loadPicks);
  const [query, setQuery] = useState("");
  const [exclude, setExclude] = useState<string[]>([]);
  const [found, setFound] = useState<LibrarySearchResult | null>(null);
  const [notSearched, setNotSearched] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const isBusy = busy !== null;

  const run = async (label: string, work: () => Promise<unknown>) => {
    setBusy(label);
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  };
  const search = () =>
    run("search", async () => {
      const result = await growthApi().librarySearch(query, exclude);
      setNotSearched(result.message);
      if (result.message) return;
      setFound(result);
      await saved.reload();
    });
  const save = (post: SearchHit) =>
    run(post.post_id, async () => {
      await growthApi().librarySave({ ...asCandidate(post), source_query: found?.query ?? query });
      setFound((old) => old && { ...old, hits: old.hits.map((hit) => (hit.post_id === post.post_id ? { ...hit, saved: true } : hit)) });
      await Promise.all([saved.reload(), picks.reload()]);
    });
  const remove = (post: LibraryItem) =>
    run(post.id, async () => {
      await growthApi().libraryUnsave(post.id);
      setFound((old) => old && { ...old, hits: old.hits.map((hit) => (hit.post_id === post.post_id ? { ...hit, saved: false } : hit)) });
      await Promise.all([saved.reload(), picks.reload()]);
    });
  const oldListError = (saved.value && saved.error) ?? picks.error;
  const pickedIds = new Set(picks.value?.picks.map((pick) => pick.id));
  const otherSaved = saved.value?.filter((post) => !pickedIds.has(post.id)) ?? [];
  const removeButton = (post: LibraryItem) => (
    <button type="button" className={btnGhost} disabled={isBusy} onClick={() => void remove(post)}>
      Remove
    </button>
  );

  return (
    <div role="tabpanel" aria-label="Library" className="space-y-8">
      <form
        className="space-y-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (query.trim() && !isBusy) void search();
        }}
      >
        <div className="flex flex-wrap items-center gap-2">
          <input aria-label="Keyword or @handle" className={`${field} min-w-[16rem] flex-1`} value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search posts on X: keyword or @handle" />
          <button type="submit" className={btn} disabled={!query.trim() || isBusy}>
            {busy === "search" ? "Searching…" : "Search"}
          </button>
        </div>
        <ExcludeChips exclude={exclude} onChange={setExclude} disabled={isBusy} />
      </form>
      {error && (
        <p role="alert" className={`text-sm ${danger}`}>
          {error}
        </p>
      )}
      {oldListError && !(saved.error && !saved.value) && <ReadFailure what="your library" error={oldListError} reload={() => Promise.all([saved.reload(), picks.reload()])} />}
      {notSearched && (
        <p role="status" className="text-sm">
          {notSearched}
        </p>
      )}
      {found && found.hits.length === 0 && !notSearched && (
        <p role="status" className={`text-sm ${muted}`}>
          No strong post for this search. Try a different word.
        </p>
      )}
      {found && found.hits.length > 0 && (
        <PostList title={`Results for ${found.query}`}>
          {found.hits.map((hit) => (
            <PostRow key={hit.post_id} post={hit} isBusy={isBusy} onStart={onStart}>
              <button type="button" className={btnGhost} disabled={isBusy || hit.saved} onClick={() => void save(hit)}>
                {hit.saved ? "Saved" : "Save"}
              </button>
            </PostRow>
          ))}
        </PostList>
      )}
      {picks.value && picks.value.picks.length > 0 && (
        <PostList title="Picked for you">
          {picks.value.picks.map((pick) => (
            <PostRow key={pick.id} post={pick} signal={pick.reason} isBusy={isBusy} onStart={onStart}>
              {removeButton(pick)}
            </PostRow>
          ))}
        </PostList>
      )}
      {!saved.value && <NotRead what="your library" error={saved.error} reload={async () => void (await Promise.all([saved.reload(), picks.reload()]))} />}
      {otherSaved.length > 0 && (
        <PostList title="Saved">
          {otherSaved.map((post) => (
            <PostRow key={post.id} post={post} isBusy={isBusy} onStart={onStart}>
              {removeButton(post)}
            </PostRow>
          ))}
        </PostList>
      )}
      {saved.value?.length === 0 && !found && !picks.value?.picks.length && <EmptyBlock title="No saved posts yet">Search for posts and save the good ones. Each one is a start for your own post.</EmptyBlock>}
    </div>
  );
}
