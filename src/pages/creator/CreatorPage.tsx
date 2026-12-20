import { useCallback, useEffect, useState } from "react";
import { InlineModelGuard } from "../../components/InlineModelGuard";
import { btn, muted, Notice, Page, PageHeader, Tabs } from "../../components/ui";
import { listen } from "../../lib/api";
import { creatorApi } from "../../lib/creatorApi";
import { firstHourLine, type FirstHourPost } from "../../lib/growth";
import { growthApi } from "../../lib/growthApi";
import type { Generated } from "../../lib/types";
import { AutoDmQueue } from "./AutoDmQueue";
import { ComposeView, type ComposeRequest } from "./ComposeView";
import { FirstHourView } from "./FirstHourView";
import { ProfilesView } from "./ProfilesView";
import { ResearchView } from "./ResearchView";
import { LibraryView } from "./LibraryView";
import { ViralPostsView } from "./ViralPostsView";

export type CreatorTab = "compose" | "growth";
export type GrowthView = "first-hour" | "viral" | "library" | "research" | "profiles" | "dms";

export const GROWTH_VIEWS: Array<{ id: GrowthView; label: string }> = [
  { id: "first-hour", label: "First hour" },
  { id: "viral", label: "Viral posts" },
  { id: "library", label: "Library" },
  { id: "research", label: "Research" },
  { id: "profiles", label: "Profiles" },
  { id: "dms", label: "DMs" },
];

const TAB_KEY = "creator.tab";
const VIEW_KEY = "creator.growthView";
const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

function stored<T extends string>(key: string, allowed: readonly T[], fallback: T): T {
  try {
    const v = localStorage.getItem(key) as T | null;
    return v && allowed.includes(v) ? v : fallback;
  } catch {
    return fallback;
  }
}

/** Prefer Research when a prior build had stored the removed What worked tab. */
export function storedGrowthView(): GrowthView {
  try {
    const v = localStorage.getItem(VIEW_KEY);
    if (v === "what-worked") return "research";
  } catch {
    /* storage is a convenience */
  }
  return stored(VIEW_KEY, GROWTH_VIEWS.map((x) => x.id), "first-hour");
}

function remember(key: string, v: string) {
  try {
    localStorage.setItem(key, v);
  } catch {
    /* storage is a convenience */
  }
}

/** The hot post with the most replies waiting, for the live strip. */
export function liveStripPost(posts: FirstHourPost[]): FirstHourPost | null {
  return posts.filter((p) => p.phase === "hot" && p.waiting > 0).sort((a, b) => b.waiting - a.waiting)[0] ?? null;
}

function GrowthSwitch({ value, onChange, waiting }: { value: GrowthView; onChange: (v: GrowthView) => void; waiting: number }) {
  return (
    <nav aria-label="Growth hacking" className="flex flex-nowrap items-center gap-x-1 overflow-x-auto text-sm whitespace-nowrap">
      {GROWTH_VIEWS.map((v, i) => (
        <span key={v.id} className="flex items-center gap-1">
          {i > 0 && <span className={muted} aria-hidden="true">·</span>}
          <button
            type="button"
            aria-current={value === v.id ? "page" : undefined}
            onClick={() => onChange(v.id)}
            className={`rounded px-1 py-0.5 ${value === v.id ? "font-medium text-zinc-950 dark:text-zinc-50" : `${muted} hover:text-zinc-950 dark:hover:text-zinc-50`}`}
          >
            {v.label}
            {v.id === "first-hour" && waiting > 0 && value !== v.id ? ` (${waiting})` : ""}
          </button>
        </span>
      ))}
    </nav>
  );
}

export function CreatorPage({ locked, onGoToSettings, onOpenAnalytics }: { locked: boolean; onGoToSettings?: () => void; onOpenAnalytics?: () => void }) {
  const capi = creatorApi();
  const [tab, setTabState] = useState<CreatorTab>(() => stored(TAB_KEY, ["compose", "growth"] as const, "compose"));
  const [view, setViewState] = useState<GrowthView>(() => storedGrowthView());
  const [request, setRequest] = useState<ComposeRequest | null>(null);
  const [pending, setPending] = useState(0);
  const [hot, setHot] = useState<FirstHourPost | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [viralKey, setViralKey] = useState(0);

  const setTab = (t: CreatorTab) => {
    setTabState(t);
    remember(TAB_KEY, t);
  };
  const setView = (v: GrowthView) => {
    setViewState(v);
    remember(VIEW_KEY, v);
  };
  const openGrowth = (v: GrowthView) => {
    setTab("growth");
    setView(v);
  };

  useEffect(() => {
    capi
      .candidates("pending")
      .then((c) => setPending(c.length))
      .catch(() => undefined);
  }, [capi, viralKey]);

  useEffect(() => {
    const g = growthApi();
    const read = () =>
      g
        .firstHour()
        .then((p) => setHot(liveStripPost(p)))
        .catch(() => undefined);
    void read();
    const t = setInterval(read, 60_000);
    const off = listen("growth:first_hour", read);
    return () => {
      clearInterval(t);
      void off.then((f) => f());
    };
  }, []);

  const toCompose = useCallback((g: Generated, label: string) => {
    setRequest({ kind: "batch", drafts: g.drafts, label });
    setTab("compose");
  }, []);
  const handled = useCallback(() => setRequest(null), []);
  const onPendingChange = useCallback((n: number) => setPending(n), []);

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
        openGrowth("profiles");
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
      if (fresh > 0) openGrowth("viral");
    });

  const showStrip = hot && !(tab === "growth" && view === "first-hour");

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

      {showStrip && hot && (
        <div className={`-mt-4 flex items-center justify-between gap-3 border-y border-zinc-200 py-2 text-sm dark:border-zinc-800 ${muted}`} role="status">
          <span>{firstHourLine(hot)}</span>
          <button type="button" className="font-medium text-zinc-950 hover:underline dark:text-zinc-50" onClick={() => openGrowth("first-hour")}>
            Open First hour →
          </button>
        </div>
      )}

      {error && <Notice tone="error">{error}</Notice>}
      {notice && <p className={`text-sm ${muted}`} aria-live="polite">{notice}</p>}

      <div className="space-y-5">
        <Tabs
          label="Creator"
          idPrefix="creator"
          tabs={[
            { id: "compose" as CreatorTab, label: "Compose" },
            { id: "growth" as CreatorTab, label: "Growth hacking" },
          ]}
          active={tab}
          onChange={setTab}
        />
        {tab === "compose" && <InlineModelGuard compact taskType="ogc_generation" onGoToSettings={onGoToSettings} onAssigned={() => undefined} />}
        <div role="tabpanel" id={`creator-panel-${tab}`} aria-labelledby={`creator-tab-${tab}`}>
          {tab === "compose" ? (
            <ComposeView
              locked={locked}
              pendingPosts={pending}
              request={request}
              onRequestHandled={handled}
              onFindViral={() => void findViral()}
              onCreateTemplates={() => void run("templates", createTemplates)}
              onWatchReplies={() => openGrowth("first-hour")}
            />
          ) : (
            <div className="space-y-6">
              <GrowthSwitch value={view} onChange={setView} waiting={hot?.waiting ?? 0} />
              {view === "first-hour" && <FirstHourView onGoToSettings={onGoToSettings} />}
              {view === "viral" && <ViralPostsView locked={locked} refreshKey={viralKey} onVariation={toCompose} onCreateTemplates={createTemplates} onPendingChange={onPendingChange} />}
              {view === "library" && <LibraryView locked={locked} onGoToSettings={onGoToSettings} onRewrite={toCompose} />}
              {view === "research" && (
                <ResearchView
                  locked={locked}
                  onGoToSettings={onGoToSettings}
                  onVariation={toCompose}
                  onTemplate={(formatId) => {
                    setRequest({ kind: "template", formatId });
                    setTab("compose");
                  }}
                  onCompose={() => setTab("compose")}
                  onOpenAnalytics={onOpenAnalytics}
                />
              )}
              {view === "profiles" && <ProfilesView locked={locked} onVariation={toCompose} onGoToSettings={onGoToSettings} />}
              {view === "dms" && <AutoDmQueue locked={locked} onGoToSettings={onGoToSettings} />}
            </div>
          )}
        </div>
      </div>
    </Page>
  );
}
