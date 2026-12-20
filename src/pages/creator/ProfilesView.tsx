import { useCallback, useEffect, useState } from "react";
import { btn, field, LoadingBlock, muted } from "../../components/ui";
import { XPostCard } from "../../components/XPostCard";
import { xPostUrl } from "../../lib/creator";
import { creatorApi } from "../../lib/creatorApi";
import { ago, compactCount, postingWindow, suggestionSignal, type Analysis, type ProfilesView as View, type Suggestion } from "../../lib/growth";
import { growthApi } from "../../lib/growthApi";
import type { Generated } from "../../lib/types";

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const link = "hover:text-zinc-950 disabled:opacity-40 dark:hover:text-zinc-50";

function NicheLine({ view, onChanged, onGoToSettings }: { view: View; onChanged: () => void; onGoToSettings?: () => void }) {
  const [topic, setTopic] = useState("");
  const add = (t: string) => void growthApi().addNiche(t).then(onChanged);
  if (view.niches.length === 0)
    return (
      <form
        className="flex flex-wrap items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (topic.trim()) add(topic.trim());
        }}
      >
        <span className={`text-sm ${muted}`}>Add a few niches to get suggestions.</span>
        <input aria-label="Niche" className={`${field} w-56`} value={topic} onChange={(e) => setTopic(e.target.value)} placeholder="e.g. indie hacking" />
        <button type="submit" className={btn} disabled={!topic.trim()}>
          Add
        </button>
      </form>
    );
  const shown = view.niches.slice(0, 6);
  return (
    <div className={`space-y-1 text-sm ${muted}`}>
      <p>
        Niches: {shown.join(", ")}
        {view.niches.length > shown.length ? ` +${view.niches.length - shown.length}` : ""}
        {onGoToSettings && (
          <>
            {" · "}
            <button type="button" className="underline" onClick={onGoToSettings}>
              Edit
            </button>
          </>
        )}
      </p>
      {view.suggested_niches.slice(0, 1).map((n) => (
        <p key={n}>
          <button type="button" className="underline" onClick={() => add(n)}>
            Add “{n}”?
          </button>
        </p>
      ))}
    </div>
  );
}

function SuggestionRow({ s, view, onLearn, onChanged }: { s: Suggestion; view: View; onLearn: () => void; onChanged: () => void }) {
  const g = growthApi();
  const [followed, setFollowed] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const act = async (fn: () => Promise<void>) => {
    setBusy(true);
    setNote(null);
    try {
      await fn();
    } catch (e) {
      setNote(message(e));
    } finally {
      setBusy(false);
    }
  };
  const follow = (undo: boolean) =>
    act(async () => {
      const r = await g.follow(s.handle, undo);
      if (r.ok) setFollowed(!undo);
      else setNote(r.message);
      if (r.ok && undo) onChanged();
    });
  return (
    <li className="space-y-1 py-3">
      <p className="text-sm">
        <span className="font-medium">{s.name || s.handle}</span> <span className={muted}>@{s.handle}{s.followers != null ? ` · ${compactCount(s.followers)} followers` : ""}</span>
      </p>
      <p className={`text-xs ${muted}`} title={`Seen ${s.posts_seen} posts`}>
        {suggestionSignal(s)}
      </p>
      <div className={`flex flex-wrap items-center justify-between gap-2 text-sm ${muted}`}>
        <span className="flex flex-wrap items-center gap-3">
          {followed ? (
            <span>
              Following ·{" "}
              <button type="button" className={`underline ${link}`} disabled={busy} onClick={() => void follow(true)}>
                Undo
              </button>
            </span>
          ) : (
            view.follow_enabled && (
              <button type="button" className={link} disabled={busy} onClick={() => void follow(false)}>
                Follow
              </button>
            )
          )}
          {!followed && (
            <>
              <button type="button" className={link} disabled={busy} onClick={() => void act(async () => (await g.watchProfile(s.handle), onChanged()))}>
                Watch
              </button>
              <button type="button" className={link} disabled={busy} onClick={() => void act(async () => (await g.dismissProfile(s.handle), onChanged()))}>
                Not relevant
              </button>
            </>
          )}
          {note && <span>{note}</span>}
        </span>
        <button type="button" className={`font-medium text-zinc-950 dark:text-zinc-50`} onClick={onLearn}>
          Learn from →
        </button>
      </div>
    </li>
  );
}

function Watching({ view, onLearn, onChanged }: { view: View; onLearn: (h: string) => void; onChanged: () => void }) {
  const g = growthApi();
  const [handle, setHandle] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [scanning, setScanning] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  return (
    <details className="border-t border-zinc-200 pt-4 dark:border-zinc-800">
      <summary className={`cursor-pointer list-none text-sm ${muted} hover:text-zinc-950 dark:hover:text-zinc-50`}>
        ▸ Watching ({view.watching.length}/{view.watchlist_cap})
      </summary>
      <ul className="mt-2 divide-y divide-zinc-200 text-sm dark:divide-zinc-800">
        {view.watching.map((w) => (
          <li key={w.id} className="flex flex-wrap items-center justify-between gap-2 py-2">
            <span>
              @{w.handle}
              <span className={`ml-2 text-xs ${muted}`}>
                {w.followers != null ? `${compactCount(w.followers)} followers · ` : ""}
                {w.last_read_at ? `last read ${ago(w.last_read_at)}` : "not read yet"}
              </span>
            </span>
            <span className={`flex items-center gap-3 ${muted}`}>
              <button type="button" className={link} onClick={() => onLearn(w.handle)}>
                Learn from →
              </button>
              <button
                type="button"
                className={link}
                disabled={scanning !== null}
                onClick={() => {
                  setScanning(w.id);
                  setNote(null);
                  creatorApi()
                    .watchScan(w.id)
                    .then((s) => setNote(`@${s.handle}: ${s.new_candidates} new viral ${s.new_candidates === 1 ? "post" : "posts"}.`))
                    .catch((e) => setNote(message(e)))
                    .finally(() => setScanning(null));
                }}
              >
                {scanning === w.id ? "Scanning…" : "Scan"}
              </button>
              <button type="button" className={link} onClick={() => void g.unwatchProfile(w.id).then(onChanged)}>
                Remove
              </button>
            </span>
          </li>
        ))}
      </ul>
      {note && <p className={`mt-2 text-sm ${muted}`}>{note}</p>}
      <form
        className="mt-3 flex flex-wrap items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          setError(null);
          const h = handle.trim().replace(/^https?:\/\/(www\.)?(x|twitter)\.com\//, "").split(/[/?]/)[0];
          g.watchProfile(h)
            .then(() => {
              setHandle("");
              onChanged();
            })
            .catch((err) => setError(message(err)));
        }}
      >
        <input aria-label="Profile to watch" className={`${field} w-64`} value={handle} onChange={(e) => setHandle(e.target.value)} placeholder="@handle or profile link" />
        <button type="submit" className={btn} disabled={!handle.trim()}>
          + Add profile
        </button>
        {error && <span className="text-sm text-rose-600 dark:text-rose-400">{error}</span>}
      </form>
    </details>
  );
}

function LearnFrom({ handle, view, locked, onBack, onVariation, onChanged }: { handle: string; view: View; locked: boolean; onBack: () => void; onVariation: (g: Generated, label: string) => void; onChanged: () => void }) {
  const g = growthApi();
  const [a, setA] = useState<Analysis | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const watching = view.watching.some((w) => w.handle.toLowerCase() === handle.toLowerCase());

  useEffect(() => {
    g.analysis(handle)
      .then(setA)
      .catch((e) => setNote(message(e)));
  }, [g, handle]);

  const refresh = async () => {
    setBusy("read");
    setNote(null);
    try {
      const r = await g.readProfile(handle);
      if (r.analysis) setA(r.analysis);
      if (r.message) setNote(r.message);
    } catch (e) {
      setNote(message(e));
    } finally {
      setBusy(null);
    }
  };

  const fromPost = async (postId: string, variation: boolean) => {
    setBusy(postId);
    setNote(null);
    try {
      const id = await g.postCandidate(handle, postId);
      if (variation) onVariation(await creatorApi().variation(id), `Variation of @${handle}`);
      else {
        await creatorApi().extract(id);
        setNote("Template ready in Compose.");
      }
    } catch (e) {
      setNote(message(e));
    } finally {
      setBusy(null);
    }
  };

  const timing = a ? postingWindow(a.top_times) : null;
  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
        <span>
          <button type="button" className="hover:underline" onClick={onBack}>
            ← Profiles
          </button>
          <span className={muted}> · @{handle}</span>
        </span>
        <span className={muted}>
          {watching ? (
            "Watching ✓"
          ) : (
            <button type="button" className={link} onClick={() => void g.watchProfile(handle).then(onChanged).catch((e) => setNote(message(e)))}>
              Watch
            </button>
          )}
        </span>
      </div>
      {!a ? (
        <LoadingBlock label="Loading" rows={2} />
      ) : (
        <>
          <p className={`flex flex-wrap items-center justify-between gap-2 text-sm ${muted}`}>
            <span>{a.read_at ? `Read from ${a.posts_read} posts and ${a.replies_read} replies, ${ago(a.read_at)}` : "Not read yet."}</span>
            <button type="button" className={btn} disabled={busy !== null || locked} onClick={() => void refresh()}>
              {busy === "read" ? "Reading…" : a.read_at ? "Refresh" : "Read profile"}
            </button>
          </p>
          {note && <p className={`text-sm ${muted}`}>{note}</p>}
          {a.read_at && a.posts_read < 3 && <p className={`text-sm ${muted}`}>Not enough posts to read patterns yet.</p>}
          {a.patterns.length > 0 && (
            <section className="space-y-1">
              <h3 className="text-sm font-medium">What works for them{a.early ? <span className={`font-normal ${muted}`}> · early read</span> : null}</h3>
              {a.patterns.map((p) => (
                <p key={p} className="text-sm">
                  {p}
                </p>
              ))}
            </section>
          )}
          {timing && (
            <section className="space-y-1">
              <h3 className="text-sm font-medium">When they post</h3>
              <p className="text-sm">{timing}</p>
            </section>
          )}
          {a.replies && (
            <section className="space-y-1">
              <h3 className="text-sm font-medium">How they reply</h3>
              <p className="text-sm">
                About {Math.round(a.replies.share * 10)} in 10 of their posts are replies, usually {a.replies.length}.
              </p>
            </section>
          )}
          {a.best_posts.length > 0 && (
            <section className="space-y-2">
              <h3 className="text-sm font-medium">Their best posts</h3>
              <ul className="divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
                {a.best_posts.slice(0, 3).map((p) => (
                  <li key={p.id}>
                    <XPostCard handle={handle} postedAt={p.posted_at} text={p.text} url={xPostUrl(handle, p.id)} metrics={{ replies: p.replies, reposts: p.reposts, likes: p.likes, bookmarks: p.bookmarks, views: p.views }} compact>
                      <div className={`flex items-center gap-3 text-sm ${muted}`}>
                        <button type="button" className={link} disabled={busy !== null || locked} onClick={() => void fromPost(p.id, false)}>
                          Extract template
                        </button>
                        <button type="button" className="font-medium text-zinc-950 dark:text-zinc-50" disabled={busy !== null || locked} onClick={() => void fromPost(p.id, true)}>
                          Write variation →
                        </button>
                      </div>
                    </XPostCard>
                  </li>
                ))}
              </ul>
            </section>
          )}
        </>
      )}
    </div>
  );
}

export function ProfilesView({ locked, onVariation, onGoToSettings }: { locked: boolean; onVariation: (g: Generated, label: string) => void; onGoToSettings?: () => void }) {
  const g = growthApi();
  const [view, setView] = useState<View | null>(null);
  const [learning, setLearning] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const load = useCallback(() => {
    g.profiles()
      .then(setView)
      .catch((e) => setError(message(e)));
  }, [g]);
  useEffect(load, [load]);

  if (error) return <p className="text-sm text-rose-600 dark:text-rose-400">{error}</p>;
  if (!view) return <LoadingBlock label="Loading profiles" />;
  if (learning) return <LearnFrom handle={learning} view={view} locked={locked} onBack={() => setLearning(null)} onVariation={onVariation} onChanged={load} />;

  return (
    <div className="space-y-4">
      <NicheLine view={view} onChanged={load} onGoToSettings={onGoToSettings} />
      {view.niches.length > 0 &&
        (view.suggestions.length === 0 ? (
          <p className={`text-sm ${muted}`}>{view.checking > 0 ? "Not enough posts captured yet. Run Scout, or check a profile." : "You're all caught up. New suggestions appear as Scout finds more."}</p>
        ) : (
          <ul className="divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
            {view.suggestions.map((s) => (
              <SuggestionRow key={s.handle} s={s} view={view} onLearn={() => setLearning(s.handle)} onChanged={load} />
            ))}
          </ul>
        ))}
      {view.checking > 0 && view.suggestions.length > 0 && <p className={`text-sm ${muted}`}>{view.checking} more being checked.</p>}
      {view.follow_enabled && view.followed_today > 0 && (
        <p className={`text-xs ${muted}`}>
          Followed {view.followed_today} of {view.follow_daily_cap} today.
        </p>
      )}
      <Watching view={view} onLearn={setLearning} onChanged={load} />
    </div>
  );
}

