import { useCallback, useState } from "react";
import { NotRead, ReadFailure } from "../../components/ReadFailure";
import { btn, btnGhost, danger, Disclosure, EmptyBlock, field, link, list, muted } from "../../components/ui";
import { XPostCard } from "../../components/XPostCard";
import { xPostUrl } from "../../lib/creator";
import { creatorApi } from "../../lib/creatorApi";
import { errorText } from "../../lib/errors";
import { ago, compactCount, postingWindow, suggestionSignal, type ProfilesView as View, type Suggestion } from "../../lib/growth";
import { growthApi } from "../../lib/growthApi";
import { useLoaded } from "../../lib/useLoaded";
import type { StartFromPost } from "../write/compose";

const loadProfiles = () => growthApi().profiles();

function TopicLine({ view, onChanged, onOpenSettings }: { view: View; onChanged: () => void; onOpenSettings: () => void }) {
  const [topic, setTopic] = useState("");
  const [error, setError] = useState<string | null>(null);
  const add = (name: string) =>
    void growthApi()
      .addNiche(name)
      .then(onChanged)
      .catch((e) => setError(errorText(e)));
  const [suggested] = view.suggested_niches;
  if (view.niches.length === 0) {
    return (
      <form
        className="flex flex-wrap items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (topic.trim()) add(topic.trim());
        }}
      >
        <label className="flex flex-wrap items-center gap-2 text-sm">
          Which topic do you write about?
          <input className={`${field} max-w-56`} value={topic} onChange={(e) => setTopic(e.target.value)} placeholder="indie hacking" />
        </label>
        <button type="submit" className={btn} disabled={!topic.trim()}>
          Add
        </button>
        {error && <span className={`text-sm ${danger}`}>{error}</span>}
      </form>
    );
  }
  return (
    <p className={`flex flex-wrap items-center gap-x-3 gap-y-1 text-sm ${muted}`}>
      <span>Your topics: {view.niches.join(", ")}</span>
      <button type="button" className={link} onClick={onOpenSettings}>
        Edit
      </button>
      {suggested && (
        <button type="button" className={link} onClick={() => add(suggested)}>
          Add “{suggested}”
        </button>
      )}
      {error && <span className={danger}>{error}</span>}
    </p>
  );
}

function SuggestionRow({ s, view, onLearn, onChanged }: { s: Suggestion; view: View; onLearn: () => void; onChanged: () => void }) {
  const api = growthApi();
  const [isFollowed, setFollowed] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [isBusy, setBusy] = useState(false);
  const act = async (work: () => Promise<unknown>) => {
    setBusy(true);
    setNote(null);
    try {
      await work();
    } catch (e) {
      setNote(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const follow = (undo: boolean) =>
    act(async () => {
      const result = await api.follow(s.handle, undo);
      if (result.ok) setFollowed(!undo);
      else setNote(result.message);
    });
  return (
    <li className="flex flex-wrap items-start justify-between gap-x-4 gap-y-2 py-3.5">
      <div className="min-w-0 flex-1 basis-64">
        <p className="text-sm">
          <span className="font-medium">{s.name || s.handle}</span> <span className={muted}>{`@${s.handle}${s.followers === null ? "" : ` · ${compactCount(s.followers)} followers`}`}</span>
        </p>
        <p className={`mt-0.5 text-sm ${muted}`}>{suggestionSignal(s)}</p>
        {note && <p className="mt-1 text-sm">{note}</p>}
      </div>
      <div className="flex flex-wrap items-center gap-1">
        {view.follow_enabled && (
          <button type="button" className={btnGhost} disabled={isBusy} onClick={() => void follow(isFollowed)}>
            {isFollowed ? "Undo follow" : "Follow"}
          </button>
        )}
        <button type="button" className={btnGhost} disabled={isBusy} onClick={() => void act(async () => (await api.dismissProfile(s.handle), onChanged()))}>
          Hide
        </button>
        <button type="button" className={btnGhost} disabled={isBusy} onClick={() => void act(async () => (await api.watchProfile(s.handle), onChanged()))}>
          Watch
        </button>
        <button type="button" className={btn} onClick={onLearn}>
          See what works
        </button>
      </div>
    </li>
  );
}

function handleFrom(typed: string): string {
  return typed
    .trim()
    .replace(/^https?:\/\/(www\.)?(x|twitter)\.com\//, "")
    .replace(/^@/, "")
    .split(/[/?]/)[0];
}

function Watching({ view, onLearn, onChanged }: { view: View; onLearn: (handle: string) => void; onChanged: () => void }) {
  const [typed, setTyped] = useState("");
  const [busyId, setBusyId] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const run = async (id: string, work: () => Promise<string | null>) => {
    setBusyId(id);
    setNote(null);
    try {
      setNote(await work());
      onChanged();
    } catch (e) {
      setNote(errorText(e));
    } finally {
      setBusyId(null);
    }
  };
  const scan = (id: string) =>
    run(id, async () => {
      const { handle, new_candidates: found } = await creatorApi().watchScan(id);
      return `@${handle}: ${found} new viral ${found === 1 ? "post" : "posts"}.`;
    });
  return (
    <Disclosure summary={`Profiles you watch (${view.watching.length})`}>
      <ul className="divide-y divide-zinc-200 text-sm dark:divide-zinc-800">
        {view.watching.map((w) => (
          <li key={w.id} className="flex flex-wrap items-center justify-between gap-2 py-2">
            <span>
              @{w.handle}
              <span className={`ml-2 text-xs ${muted}`}>{w.last_read_at ? `Read ${ago(w.last_read_at)}` : "Not read yet"}</span>
            </span>
            <span className="flex flex-wrap items-center gap-1">
              <button type="button" className={btnGhost} disabled={busyId !== null} onClick={() => void run(w.id, async () => (await growthApi().unwatchProfile(w.id), null))}>
                Remove
              </button>
              <button type="button" className={btnGhost} disabled={busyId !== null} onClick={() => void scan(w.id)}>
                {busyId === w.id ? "Reading…" : "Look for viral posts"}
              </button>
              <button type="button" className={btn} onClick={() => onLearn(w.handle)}>
                See what works
              </button>
            </span>
          </li>
        ))}
      </ul>
      {note && (
        <p role="status" className="text-sm">
          {note}
        </p>
      )}
      <form
        className="flex flex-wrap items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          void run("add", async () => (await growthApi().watchProfile(handleFrom(typed)), setTyped(""), null));
        }}
      >
        <input aria-label="Profile to watch" className={`${field} max-w-64`} value={typed} onChange={(e) => setTyped(e.target.value)} placeholder="@handle or profile link" />
        <button type="submit" className={btn} disabled={!typed.trim() || busyId !== null}>
          Watch
        </button>
      </form>
    </Disclosure>
  );
}

function LearnFrom({ handle, isWatched, onBack, onStart, onChanged }: { handle: string; isWatched: boolean; onBack: () => void; onStart: StartFromPost; onChanged: () => void }) {
  const api = growthApi();
  const load = useCallback(() => growthApi().analysis(handle), [handle]);
  const analysis = useLoaded(load);
  const [isBusy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const run = async (work: () => Promise<string | null>) => {
    setBusy(true);
    setNote(null);
    try {
      setNote(await work());
    } catch (e) {
      setNote(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const read = () =>
    run(async () => {
      const { message } = await api.readProfile(handle);
      await analysis.reload();
      return message;
    });
  const a = analysis.value;
  const timing = a ? postingWindow(a.top_times) : null;

  return (
    <div className="space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <button type="button" className={`${btnGhost} -ml-3`} onClick={onBack}>
          ← Profiles
        </button>
        {!isWatched && (
          <button type="button" className={btnGhost} disabled={isBusy} onClick={() => void run(async () => (await api.watchProfile(handle), onChanged(), null))}>
            Watch
          </button>
        )}
      </div>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-lg font-semibold">@{handle}</h2>
          {a?.read_at && <p className={`text-sm ${muted}`}>{`From ${a.posts_read} posts and ${a.replies_read} replies, read ${ago(a.read_at)}`}</p>}
        </div>
        <button type="button" className={btn} disabled={isBusy} onClick={() => void read()}>
          {isBusy ? "Reading…" : a?.read_at ? "Read again" : "Read this profile"}
        </button>
      </div>
      {note && (
        <p role="status" className="text-sm">
          {note}
        </p>
      )}
      {!a && <NotRead what="this profile" {...analysis} rows={2} />}
      {a && analysis.error && <ReadFailure what="this profile" error={analysis.error} reload={analysis.reload} />}
      {a && !a.read_at && <p className={`text-sm ${muted}`}>The app reads the last posts of this profile in the X window and shows what does well.</p>}
      {a?.read_at && a.posts_read < 3 && <p className={`text-sm ${muted}`}>Too few posts to see a pattern.</p>}
      {a && (a.patterns.length > 0 || timing || a.replies) && (
        <section className="space-y-1 text-sm">
          <h3 className="text-base font-semibold">What works for them</h3>
          {a.patterns.map((pattern) => (
            <p key={pattern}>{pattern}</p>
          ))}
          {timing && <p>{timing}</p>}
          {a.replies && <p>{`About ${Math.round(a.replies.share * 10)} in 10 of their posts are replies, usually ${a.replies.length}.`}</p>}
        </section>
      )}
      {a && a.best_posts.length > 0 && (
        <section className="space-y-2">
          <h3 className="text-base font-semibold">Their best posts</h3>
          <ul className={list}>
            {a.best_posts.slice(0, 3).map((post) => (
              <li key={post.id}>
                <XPostCard handle={handle} postedAt={post.posted_at} text={post.text} url={xPostUrl(handle, post.id)} metrics={{ replies: post.replies, reposts: post.reposts, likes: post.likes, bookmarks: post.bookmarks, views: post.views }} compact>
                  <button type="button" className={btn} disabled={isBusy} onClick={() => onStart({ handle, text: post.text }, () => growthApi().postCandidate(handle, post.id))}>
                    Write from this
                  </button>
                </XPostCard>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}

export function ProfilesView({ onStart, onOpenSettings }: { onStart: StartFromPost; onOpenSettings: () => void }) {
  const profiles = useLoaded(loadProfiles);
  const [learning, setLearning] = useState<string | null>(null);
  const view = profiles.value;
  const reload = () => void profiles.reload();
  if (!view) return <NotRead what="the profiles" {...profiles} />;
  if (learning) {
    const isWatched = view.watching.some((w) => w.handle.toLowerCase() === learning.toLowerCase());
    return <LearnFrom handle={learning} isWatched={isWatched} onBack={() => setLearning(null)} onStart={onStart} onChanged={reload} />;
  }
  return (
    <div role="tabpanel" aria-label="Profiles" className="space-y-6">
      <TopicLine view={view} onChanged={reload} onOpenSettings={onOpenSettings} />
      {view.niches.length > 0 && view.suggestions.length === 0 && (
        <EmptyBlock title="No new profiles">{view.checking > 0 ? `The app checks ${view.checking} more ${view.checking === 1 ? "profile" : "profiles"}.` : "Scout finds more while it reads posts in your topics."}</EmptyBlock>
      )}
      {view.suggestions.length > 0 && (
        <ul aria-label="Suggested profiles" className={list}>
          {view.suggestions.map((s) => (
            <SuggestionRow key={s.handle} s={s} view={view} onLearn={() => setLearning(s.handle)} onChanged={reload} />
          ))}
        </ul>
      )}
      <Watching view={view} onLearn={setLearning} onChanged={reload} />
    </div>
  );
}
