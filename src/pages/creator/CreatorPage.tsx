import { useCallback, useEffect, useState } from "react";
import { InlineModelGuard } from "../../components/InlineModelGuard";
import { btn, btnGhost, muted, Notice, Page, PageHeader } from "../../components/ui";
import { listen } from "../../lib/api";
import { creatorApi } from "../../lib/creatorApi";
import { chooseNext, composeWriteIdle, CREATOR_PLACES, quieterNext, type CreatorPlace, type NextChoice, type QuietHint } from "../../lib/creatorNext";
import { type FirstHourPost, type Suggestion, type WhatWorked } from "../../lib/growth";
import { growthApi } from "../../lib/growthApi";
import type { FormatRecord, Generated, PostQueueItem } from "../../lib/types";
import { AutoDmQueue } from "./AutoDmQueue";
import { ComposeView, type ComposeRequest } from "./ComposeView";
import { FirstHourView } from "./FirstHourView";
import { ProfilesView } from "./ProfilesView";
import { ResearchView } from "./ResearchView";
import { LibraryView } from "./LibraryView";
import { ViralPostsView } from "./ViralPostsView";

export type GrowthView = CreatorPlace;
export const GROWTH_VIEWS = CREATOR_PLACES;

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const COMPOSE_STORE = "creator.compose";

export function liveStripPost(posts: FirstHourPost[]): FirstHourPost | null {
  return posts.filter((p) => p.phase === "hot" && p.waiting > 0).sort((a, b) => b.waiting - a.waiting)[0] ?? null;
}

function PlacesRow({ onOpen }: { onOpen: (place: CreatorPlace) => void }) {
  return (
    <nav aria-label="Places" className="flex flex-nowrap items-center gap-x-1 overflow-x-auto text-sm whitespace-nowrap">
      {CREATOR_PLACES.map((v, i) => (
        <span key={v.id} className="flex items-center gap-1">
          {i > 0 && (
            <span className={muted} aria-hidden="true">
              ·
            </span>
          )}
          <button type="button" onClick={() => onOpen(v.id)} className={`rounded px-1 py-0.5 ${muted} hover:text-zinc-950 dark:hover:text-zinc-50`}>
            {v.label}
          </button>
        </span>
      ))}
    </nav>
  );
}

function NextBlock({
  choice,
  hints,
  busy,
  locked,
  onAct,
  onNotNow,
  onHint,
}: {
  choice: NextChoice;
  hints: QuietHint[];
  busy: boolean;
  locked: boolean;
  onAct: () => void;
  onNotNow: () => void;
  onHint: (place: CreatorPlace) => void;
}) {
  return (
    <section aria-label="Next" className="space-y-2 border-y border-zinc-200 py-3 dark:border-zinc-800">
      <p className="text-sm font-medium">Next</p>
      <div className="flex flex-wrap items-center justify-between gap-3 text-sm">
        <p>{choice.line}</p>
        <span className="flex flex-wrap items-center gap-2">
          <button type="button" className={btn} disabled={busy || locked} onClick={onAct}>
            {choice.action}
          </button>
          <button type="button" className={btnGhost} onClick={onNotNow}>
            Not now
          </button>
        </span>
      </div>
      {hints.length > 0 && (
        <p className={`text-xs ${muted}`}>
          Also:{" "}
          {hints.map((h, i) => (
            <span key={h.place}>
              {i > 0 ? " · " : ""}
              <button type="button" className="underline-offset-2 hover:underline" onClick={() => onHint(h.place)}>
                {h.text}
              </button>
            </span>
          ))}
        </p>
      )}
    </section>
  );
}

export function CreatorPage({ locked, onGoToSettings, onOpenAnalytics }: { locked: boolean; onGoToSettings?: () => void; onOpenAnalytics?: () => void }) {
  const capi = creatorApi();
  const [place, setPlace] = useState<CreatorPlace | null>(null);
  const [request, setRequest] = useState<ComposeRequest | null>(null);
  const [pending, setPending] = useState(0);
  const [hot, setHot] = useState<FirstHourPost | null>(null);
  const [queue, setQueue] = useState<PostQueueItem[]>([]);
  const [saveCount, setSaveCount] = useState(0);
  const [formats, setFormats] = useState<FormatRecord[]>([]);
  const [whatWorked, setWhatWorked] = useState<WhatWorked | null>(null);
  const [pick, setPick] = useState<{ id: string } | null>(null);
  const [pickCount, setPickCount] = useState(0);
  const [profile, setProfile] = useState<Suggestion | null>(null);
  const [writeIdle, setWriteIdle] = useState(() => composeWriteIdle(typeof localStorage === "undefined" ? null : localStorage.getItem(COMPOSE_STORE)));
  const [focusPickId, setFocusPickId] = useState<string | null>(null);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [viralKey, setViralKey] = useState(0);

  const loadHome = useCallback(() => {
    const g = growthApi();
    return Promise.all([capi.candidates("pending"), capi.queueList(), capi.savesList(), capi.formats("working", false), g.whatWorked(), g.libraryPicked(), g.profiles()])
      .then(([c, q, saves, f, worked, picked, profiles]) => {
        setPending(c.length);
        setQueue(q);
        setSaveCount(saves.length);
        setFormats(f);
        setWhatWorked(worked);
        setPick(picked.picks[0] ? { id: picked.picks[0].id } : null);
        setPickCount(picked.picks.length);
        setProfile(profiles.suggestions[0] ?? null);
      })
      .catch(() => undefined);
  }, [capi]);

  useEffect(() => {
    void loadHome();
  }, [loadHome, viralKey]);

  useEffect(() => {
    const g = growthApi();
    const read = () => {
      g.firstHour()
        .then((p) => setHot(liveStripPost(p)))
        .catch(() => undefined);
      void loadHome();
    };
    void read();
    const t = setInterval(read, 60_000);
    const off = listen("growth:first_hour", read);
    return () => {
      clearInterval(t);
      void off.then((f) => f());
    };
  }, [loadHome]);

  const goHome = useCallback(() => {
    setPlace(null);
    setFocusPickId(null);
  }, []);
  const toCompose = useCallback((g: Generated, label: string) => {
    setRequest({ kind: "batch", drafts: g.drafts, label });
    setPlace(null);
  }, []);
  const handled = useCallback(() => setRequest(null), []);
  const onPendingChange = useCallback((n: number) => setPending(n), []);
  const onWriteIdle = useCallback((idle: boolean) => setWriteIdle(idle), []);
  const openPlace = (next: CreatorPlace) => {
    setFocusPickId(null);
    setPlace(next);
  };

  const run = async (label: string, fn: () => Promise<void>) => {
    setBusy(label);
    setError(null);
    setNotice(null);
    try {
      await fn();
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(null);
    }
  };

  const createTemplates = async () => {
    const r = await capi.extractPending();
    setViralKey((k) => k + 1);
    if (r.stopped_reason) setError(r.stopped_reason);
    else setNotice(r.created + r.merged > 0 ? `${r.created} new ${r.created === 1 ? "template" : "templates"}${r.merged ? `, ${r.merged} matched ones you have` : ""}.` : "Nothing new to learn from yet.");
  };

  const findViral = () =>
    run("find", async () => {
      const list = await capi.watchlist();
      if (list.length === 0) {
        setPlace("profiles");
        setNotice("Watch a few profiles first. Posts Scout finds also show up in Viral posts.");
        return;
      }
      let fresh = 0;
      for (const [i, w] of list.entries()) {
        setNotice(`Checking @${w.handle} (${i + 1}/${list.length})…`);
        fresh += (await capi.watchScan(w.id)).new_candidates;
      }
      setViralKey((k) => k + 1);
      setNotice(fresh > 0 ? `Found ${fresh} new viral ${fresh === 1 ? "post" : "posts"}.` : `Checked ${list.length} ${list.length === 1 ? "profile" : "profiles"}. Nothing new went viral.`);
      if (fresh > 0) setPlace("viral");
    });

  const nextInput = { hot, queue, saveCount, writeIdle, pendingViral: pending, whatWorked, formats, pick, pickCount, profile };
  const choice = chooseNext(nextInput);
  const hints = quieterNext(nextInput, choice);
  const showNext = place === null && dismissed !== choice.key;
  const placeLabel = CREATOR_PLACES.find((p) => p.id === place)?.label ?? "";

  const actNext = () => {
    const target = choice.target;
    switch (target.type) {
      case "place":
        openPlace(target.place);
        return;
      case "queue":
        setRequest({ kind: "queue" });
        return;
      case "saves":
        setRequest({ kind: "saves" });
        return;
      case "templates":
        void run("templates", createTemplates);
        return;
      case "pattern":
        if (target.formatId) setRequest({ kind: "template", formatId: target.formatId });
        return;
      case "pick":
        setFocusPickId(target.pickId);
        setPlace("library");
        return;
      case "find-viral":
        void findViral();
        return;
      case "write":
        document.getElementById("creator-templates")?.scrollIntoView({ block: "nearest" });
        return;
    }
  };

  return (
    <Page>
      <PageHeader
        title="Creator"
        actions={
          <button type="button" className={btn} disabled={busy !== null || locked} onClick={() => void findViral()}>
            {busy === "find" ? "Looking…" : "Find viral formats"}
          </button>
        }
      />

      {error && <Notice tone="error">{error}</Notice>}
      {notice && (
        <p className={`text-sm ${muted}`} aria-live="polite">
          {notice}
        </p>
      )}

      {place === null ? (
        <div className="space-y-5">
          {showNext && <NextBlock choice={choice} hints={hints} busy={busy !== null} locked={locked} onAct={actNext} onNotNow={() => setDismissed(choice.key)} onHint={openPlace} />}
          <InlineModelGuard compact taskType="ogc_generation" onGoToSettings={onGoToSettings} onAssigned={() => undefined} />
          <ComposeView
            locked={locked}
            pendingPosts={pending}
            request={request}
            onRequestHandled={handled}
            onFindViral={() => void findViral()}
            onCreateTemplates={() => void run("templates", createTemplates)}
            onWatchReplies={() => openPlace("first-hour")}
            onWriteIdle={onWriteIdle}
            onHomeChanged={() => void loadHome()}
          />
          <PlacesRow onOpen={openPlace} />
        </div>
      ) : (
        <div className="space-y-6">
          <button type="button" className="text-sm underline-offset-2 hover:underline" onClick={goHome}>
            ← Creator · {placeLabel}
          </button>
          {place === "first-hour" && <FirstHourView onGoToSettings={onGoToSettings} />}
          {place === "viral" && <ViralPostsView locked={locked} refreshKey={viralKey} onVariation={toCompose} onCreateTemplates={createTemplates} onPendingChange={onPendingChange} />}
          {place === "library" && <LibraryView locked={locked} onGoToSettings={onGoToSettings} onRewrite={toCompose} focusPickId={focusPickId} />}
          {place === "research" && (
            <ResearchView
              locked={locked}
              onGoToSettings={onGoToSettings}
              onVariation={toCompose}
              onTemplate={(formatId) => {
                setRequest({ kind: "template", formatId });
                setPlace(null);
              }}
              onCompose={goHome}
              onOpenAnalytics={onOpenAnalytics}
            />
          )}
          {place === "profiles" && <ProfilesView locked={locked} onVariation={toCompose} onGoToSettings={onGoToSettings} />}
          {place === "dms" && <AutoDmQueue locked={locked} onGoToSettings={onGoToSettings} />}
        </div>
      )}
    </Page>
  );
}
