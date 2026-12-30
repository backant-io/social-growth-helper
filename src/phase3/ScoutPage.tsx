import { useCallback, useEffect, useRef, useState } from "react";
import { api, listen } from "../lib/api";
import { checkModel } from "../lib/checkModel";
import { errorText } from "../lib/errors";
import { growthApi } from "../lib/growthApi";
import { useLoaded } from "../lib/useLoaded";
import { InlineModelGuard } from "../components/InlineModelGuard";
import { NotRead, ReadFailure } from "../components/ReadFailure";
import { XPostCard } from "../components/XPostCard";
import { ActionNotice, EmptyBlock, Modal, Page, PageHeader, Segmented } from "../components/ui";
import { p3 } from "./api";
import { useShortcuts } from "./hooks";
import { KeywordField } from "./KeywordField";
import { WatchedFeed } from "./WatchedFeed";
import { DEFAULT_TARGET, DEFAULT_THRESHOLD, sameKeywords, scoreLine, sessionCounts, sessionParams, toScoutFeed, waitsForReply, type RepostChoice, type ScoutFeed } from "./logic";
import { skipReply } from "./replies";
import { ReplyBox } from "./ReplyBox";
import { emptySessionHelp, modelHelp, type HelpStep } from "./scoutHelp";
import { ScoutHelpNotice } from "./ScoutHelpNotice";
import type { Go } from "../lib/place";
import { ignoreClicksAfterAMove } from "../lib/steadyClicks";
import { useSteadyOrder } from "../lib/useSteadyOrder";
import type { CompletionStatus, EmptyReason, ModelProblem, QueueItem, ScoutProgress, SessionView } from "./types";
import { btn, btnGhost, btnPrimary, input, muted, Notice } from "./ui";

const loadWatched = () => growthApi().watchlist();

interface Props {
  startOpen: boolean;
  go: Go;
  onFinishSetup?: () => void;
}

interface Problem {
  text: string;
  tryAgain: () => void;
}

function ProblemNotice({ problem }: { problem: Problem | null | undefined }) {
  if (!problem) return null;
  return (
    <div className="mb-2">
      <ActionNotice
        tone="error"
        action={
          <button type="button" className={btn} onClick={problem.tryAgain}>
            Try again
          </button>
        }
      >
        {problem.text}
      </ActionNotice>
    </div>
  );
}

const idOf = (item: QueueItem) => item.evaluation_id;

export function ScoutPage({ startOpen, go, onFinishSetup }: Props) {
  const [feed, setFeed] = useState<ScoutFeed>("for_you");
  const [niches, setNiches] = useState<string[]>([]);
  const [ownKeywords, setKeywords] = useState<string[] | null>(null);
  const keywords = ownKeywords ?? niches;
  const [target, setTarget] = useState(DEFAULT_TARGET);
  const [threshold, setThreshold] = useState(DEFAULT_THRESHOLD);
  const [running, setRunning] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [paused, setPaused] = useState(false);
  const [waiting, setWaiting] = useState(false);
  const [progress, setProgress] = useState<ScoutProgress | null>(null);
  const [queue, setQueue] = useState<QueueItem[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [readError, setReadError] = useState<string | null>(null);
  const [selection, setSelection] = useState<{ id: string | null; index: number }>({ id: null, index: 0 });
  const [busy, setBusy] = useState(false);
  const [setup, setSetup] = useState(startOpen);
  const [startError, setStartError] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [completion, setCompletion] = useState<CompletionStatus>({ scoring: true, drafting: true, browser_navigation: true, drafting_problem: null, scoring_problem: null });
  const [last, setLast] = useState<SessionView>();
  const [helping, setHelping] = useState(false);
  const [draftRound, setDraftRound] = useState(0);
  const [quoteTurns, setQuoteTurns] = useState<Record<string, number>>({});
  const [cardProblems, setCardProblems] = useState<Record<string, Problem | null>>({});
  const [repostBusy, setRepostBusy] = useState<Record<string, boolean>>({});
  const remembered = useRef(false);
  const stoppingRef = useRef(false);
  const reloadSeq = useRef(0);
  const [sessionId, setSessionId] = useState<string | null>(null);
  const [sessionTarget, setSessionTarget] = useState(DEFAULT_TARGET);

  const refreshQueue = useCallback(() => void p3.scoutQueue().then(setQueue).catch(() => undefined), []);
  const refreshCompletion = useCallback(() => void p3.completionStatus().then(setCompletion).catch(() => undefined), []);
  const showModelProblem = useCallback((problem: ModelProblem) => setCompletion((c) => ({ ...c, drafting_problem: problem })), []);
  const visible = useSteadyOrder(queue.filter(waitsForReply), idOf);
  const place = visible.findIndex((item) => idOf(item) === selection.id);
  const selected = place >= 0 ? place : Math.max(0, Math.min(selection.index, visible.length - 1));
  const selectedId = visible.length > 0 ? idOf(visible[selected]) : null;
  if (selectedId !== selection.id || selected !== selection.index) setSelection({ id: selectedId, index: selected });

  const read = useCallback(async () => {
    const seq = ++reloadSeq.current;
    const [status, q, comp, preferences] = await Promise.all([p3.scoutStatus(), p3.scoutQueue(), p3.completionStatus(), api.getPreferences()]);
    if (seq !== reloadSeq.current) return;
    setNiches(preferences.niche_topics);
    setReadError(null);
    setRunning(status.running);
    setSessionId(status.running ? status.session_id : null);
    if (status.running) {
      setSetup(false);
      const n = status.last_params?.stop_after_queued;
      if (n) setSessionTarget(n);
    } else {
      setProgress(null);
      setPaused(false);
      setStopping(false);
      stoppingRef.current = false;
    }
    setCompletion(comp);
    setLast(status.recent[0]);
    setThreshold(status.threshold);
    if (!remembered.current && status.last_params) {
      remembered.current = true;
      setFeed(toScoutFeed(status.last_params.feed_source));
      if (status.last_params.stop_after_queued) setTarget(status.last_params.stop_after_queued);
    }
    setQueue(q);
    setLoaded(true);
  }, []);
  const reload = useCallback(() => read().catch((e) => setReadError(errorText(e))), [read]);

  useEffect(() => {
    void reload();
    const offs = [
      listen<ScoutProgress>("scout:progress", (p) => {
        if (stoppingRef.current) return;
        setSessionId((cur) => cur ?? p.session_id);
        setProgress(p);
        setPaused(false);
        setWaiting(false);
        refreshQueue();
        refreshCompletion();
      }),
      listen("scout:waiting", () => {
        if (!stoppingRef.current) setWaiting(true);
      }),
      listen<{ summary: { why: EmptyReason | null } }>("scout:finished", (e) => {
        if (e.summary.why) setError(null);
        reloadSeq.current += 1;
        stoppingRef.current = false;
        setStopping(false);
        setRunning(false);
        setSessionId(null);
        setProgress(null);
        setPaused(false);
        void reload();
      }),
      listen<{ message: string }>("scout:error", (e) => setError(e.message)),
      listen("scout:paused", () => {
        if (!stoppingRef.current) setPaused(true);
      }),
      listen("scout:resumed", () => setPaused(false)),
      listen("publish:update", () => refreshQueue()),
    ];
    return () => offs.forEach((o) => void o.then((f) => f()));
  }, [reload, refreshQueue, refreshCompletion]);

  const openSetup = () => {
    setStartError(null);
    setKeywords(null);
    setSetup(true);
  };

  const watched = useLoaded(loadWatched);
  const needsSource = (feed === "keywords" && keywords.length === 0) || (feed === "watchlist" && watched.value?.length === 0);

  useEffect(() => {
    if (!running) setWaiting(false);
  }, [running]);

  const start = async () => {
    if (needsSource) return;
    setStartError(null);
    setError(null);
    setBusy(true);
    try {
      const n = Math.max(1, Math.min(500, Math.round(target) || 1));
      const id = await p3.scoutStart(sessionParams(feed, n, threshold, keywords));
      reloadSeq.current += 1;
      stoppingRef.current = false;
      setStopping(false);
      setProgress(null);
      setSessionId(id);
      setSessionTarget(n);
      setRunning(true);
      setSetup(false);
    } catch (e) {
      setStartError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const stop = async () => {
    if (stoppingRef.current) return;
    stoppingRef.current = true;
    setStopping(true);
    setError(null);
    try {
      await p3.scoutStop();
      reloadSeq.current += 1;
      setRunning(false);
      setSessionId(null);
      setProgress(null);
      setPaused(false);
      await reload();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      stoppingRef.current = false;
      setStopping(false);
    }
  };

  const doOnCard = async (id: string, failure: string, work: () => Promise<void>): Promise<void> => {
    setCardProblems((problems) => ({ ...problems, [id]: null }));
    try {
      await work();
    } catch (e) {
      const problem = { text: `${failure}: ${errorText(e)}`, tryAgain: () => void doOnCard(id, failure, work) };
      setCardProblems((problems) => ({ ...problems, [id]: problem }));
    }
  };

  const dismiss = (id: string) =>
    doOnCard(id, "Not skipped", async () => {
      await p3.scoutDismiss(id, "other");
      setQueue((q) => q.filter((item) => idOf(item) !== id));
    });

  const quoteInstead = (id: string) =>
    doOnCard(id, "Didn't change to a quote", async () => {
      const draft = await p3.draftOpen(id);
      await p3.draftSetMode(draft.id, "quote");
      setQuoteTurns((turns) => ({ ...turns, [id]: (turns[id] ?? 0) + 1 }));
    });

  const repost = (item: QueueItem) =>
    doOnCard(idOf(item), item.reposted ? "Didn't undo the repost" : "Didn't repost", async () => {
      setRepostBusy((busyCards) => ({ ...busyCards, [idOf(item)]: true }));
      try {
        const { ok, message } = await p3.engage(item.post.observed_id, "repost", item.reposted);
        if (!ok) throw new Error((message ?? "X did not answer.").replace(/^repost failed: /, ""));
        refreshQueue();
      } finally {
        setRepostBusy((busyCards) => ({ ...busyCards, [idOf(item)]: false }));
      }
    });

  const chooseRepost = (item: QueueItem, choice: RepostChoice) => (choice === "quote" ? quoteInstead(idOf(item)) : repost(item));

  const isOnScreen = (_: QueueItem, i: number) => {
    const { top, bottom, height } = document.getElementById(`scout-card-${i}`)?.getBoundingClientRect() ?? new DOMRect();
    return Math.min(bottom, window.innerHeight) - Math.max(top, 0) >= Math.min(height, window.innerHeight) / 2;
  };

  const focusCard = (i: number) => {
    if (visible[i]) setSelection({ id: idOf(visible[i]), index: i });
    document.getElementById(`scout-card-${i}`)?.scrollIntoView({ block: "center" });
  };

  useShortcuts((a) => {
    if (a === "help" || a === "palette") return false;
    const seen = visible.findIndex(isOnScreen);
    if (seen >= 0 && !isOnScreen(visible[selected], selected)) focusCard(seen);
    else if (a === "next") focusCard(Math.min(visible.length - 1, selected + 1));
    else if (a === "prev") focusCard(Math.max(0, selected - 1));
    else if (a === "dismiss" && selectedId) skipReply(selectedId, visible[selected].draft_text, () => void dismiss(selectedId));
    else if (visible[selected]) document.querySelector<HTMLElement>(`#scout-card-${selected} textarea`)?.focus();
    else return false;
  });

  const openModels = () => go({ section: "settings", tab: "models" });
  const takeStep = async (step: HelpStep) => {
    if (step.kind === "start_again") return openSetup();
    if (step.kind === "open_models") return openModels();
    if (step.kind === "open_preferences") return go({ section: "settings", tab: "general" });
    setHelping(true);
    setError(null);
    try {
      if (step.kind === "open_x") await api.launchX();
      if (step.kind === "lower_limit") await p3.setThreshold(step.limit);
      if (step.kind === "check_model") {
        await checkModel(step.accountId);
        setDraftRound((round) => round + 1);
      }
      await reload();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setHelping(false);
    }
  };

  const modelProblem = completion.drafting_problem ?? completion.scoring_problem;
  const help = modelProblem ? modelHelp(modelProblem) : running ? null : emptySessionHelp(last, queue);
  const guardHasTheSameFix = !completion.drafting && help?.step.kind === "open_models";

  const { found, goal } = sessionCounts(progress, queue, sessionId, sessionTarget);

  return (
    <Page>
      <PageHeader
        title="Scout"
        actions={
          <div className="flex items-center gap-2">
            <button type="button" className={btnGhost} onClick={() => go({ section: "voice", tab: "replies" })}>
              Reply prompt
            </button>
            {running ? (
              <button type="button" data-testid="scout-stop" className={btn} onClick={() => void stop()} disabled={stopping}>
                {stopping ? "Stopping…" : "Stop"}
              </button>
            ) : (
              <button type="button" data-testid="scout-start" className={btnPrimary} onClick={openSetup}>
                Start scouting
              </button>
            )}
          </div>
        }
      />

      {error && <Notice tone="error">{error}</Notice>}
      {loaded && readError && <ReadFailure what="the posts of Scout" error={readError} reload={reload} />}
      {paused && <Notice tone="info">Paused while you use the X window. It resumes a few seconds after you stop.</Notice>}
      {loaded && help && !guardHasTheSameFix && <ScoutHelpNotice help={help} busy={helping} onStep={() => void takeStep(help.step)} />}
      {!completion.drafting && <InlineModelGuard taskType="reply_drafting" onAssigned={reload} onGoToSettings={openModels} compact />}

      {running && (
        <p aria-live="polite" className="text-sm font-medium tabular-nums">
          {found} of {goal} posts found this session
          <span className={`ml-2 font-normal ${muted}`}>
            {progress?.session_id === sessionId ? progress.scanned : 0} read
            {waiting ? " · Checking for new posts…" : progress?.session_id === sessionId && progress.keyword ? ` · “${progress.keyword}”` : ""}
          </span>
        </p>
      )}

      {setup && (loaded || readError) && (
        <Modal
          title="Start scouting"
          onClose={() => !busy && setSetup(false)}
          actions={
            <>
              <button type="button" className={btn} onClick={() => setSetup(false)} disabled={busy}>
                Cancel
              </button>
              <button type="button" data-testid="scout-confirm-start" className={btnPrimary} onClick={start} disabled={busy || needsSource}>
                {busy ? "Starting…" : "Start"}
              </button>
            </>
          }
        >
          <div className="space-y-5">
            {startError && !onFinishSetup && <Notice tone="error">{startError}</Notice>}
            {startError && onFinishSetup && (
              <ActionNotice
                tone="error"
                action={
                  <button
                    type="button"
                    className={btn}
                    onClick={() => {
                      setSetup(false);
                      onFinishSetup();
                    }}
                  >
                    Finish setup
                  </button>
                }
              >
                {startError}
              </ActionNotice>
            )}
            <div>
              <span className={`mb-1.5 block text-sm ${muted}`}>Feed</span>
              <Segmented
                label="Feed"
                value={feed}
                options={[
                  { value: "for_you", label: "For You" },
                  { value: "following", label: "Following" },
                  { value: "keywords", label: "Keywords" },
                  { value: "watchlist", label: "Watched" },
                ]}
                onChange={setFeed}
              />
            </div>
            {feed === "keywords" && (
              <KeywordField
                keywords={keywords}
                onChange={setKeywords}
                onReset={niches.length && !sameKeywords(keywords, niches) ? () => setKeywords(null) : undefined}
                onSubmit={() => !busy && void start()}
              />
            )}
            {feed === "watchlist" &&
              (watched.value ? <WatchedFeed count={watched.value.length} onChoose={() => go({ section: "discover", tab: "profiles" })} /> : <NotRead what="the profiles that you watch" {...watched} rows={1} />)}
            <label className="block">
              <span className={`mb-1.5 block text-sm ${muted}`}>Posts to find</span>
              <input type="number" min={1} max={500} value={target} onChange={(e) => setTarget(Number(e.target.value))} onKeyDown={(e) => e.key === "Enter" && !busy && void start()} className={`${input} w-28`} data-autofocus />
            </label>
            <p className={`text-xs ${muted}`}>
              Scout stops when it has this many, or when you select Stop.
            </p>
          </div>
        </Modal>
      )}

      {!loaded ? (
        <NotRead what="the posts of Scout" error={readError} reload={reload} />
      ) : visible.length === 0 ? (
        <EmptyBlock title={running ? "Looking for posts" : "No posts to answer"}>{running ? "Good posts show up here while Scout reads." : "Start Scout. It reads X for you and shows the posts worth an answer."}</EmptyBlock>
      ) : (
        <ul ref={ignoreClicksAfterAMove} className="divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
          {visible.map((item, i) => (
            <li key={item.evaluation_id} id={`scout-card-${i}`}>
              <XPostCard
                handle={item.post.handle}
                name={item.post.author_name || undefined}
                avatarUrl={item.post.avatar_url}
                verified={item.author_verified}
                postedAt={item.posted_at}
                text={item.post.text}
                media={item.post.media}
                url={item.post.url}
                metrics={item.metrics}
                signal={scoreLine(item.score, item.breakout_flags ?? [])}
                signalTitle={[item.angle && `Angle: ${item.angle}`, item.reasoning].filter(Boolean).join("\n") || undefined}
                selected={i === selected}
                onSelect={() => setSelection({ id: idOf(item), index: i })}
                onRepostChoice={(choice) => void chooseRepost(item, choice)}
                reposted={item.reposted}
                repostBusy={Boolean(repostBusy[item.evaluation_id])}
              >
                <ProblemNotice problem={cardProblems[idOf(item)]} />
                <ReplyBox
                  key={`${quoteTurns[item.evaluation_id] ?? 0}-${draftRound}`}
                  item={item}
                  canDraft={completion.drafting}
                  autoDraft={!completion.drafting_problem}
                  onModelProblem={showModelProblem}
                  onDismiss={() => void dismiss(idOf(item))}
                  onChanged={refreshQueue}
                />
              </XPostCard>
            </li>
          ))}
        </ul>
      )}
    </Page>
  );
}
