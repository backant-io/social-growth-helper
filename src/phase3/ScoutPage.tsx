import { useCallback, useEffect, useRef, useState } from "react";
import { api, listen } from "../lib/api";
import { checkModel } from "../lib/checkModel";
import { errorText } from "../lib/errors";
import { InlineModelGuard } from "../components/InlineModelGuard";
import { NotRead, ReadFailure } from "../components/ReadFailure";
import { XPostCard } from "../components/XPostCard";
import { ActionNotice, EmptyBlock, Modal, Page, PageHeader, Segmented } from "../components/ui";
import { p3 } from "./api";
import { useShortcuts } from "./hooks";
import { KeywordField } from "./KeywordField";
import { DEFAULT_TARGET, DEFAULT_THRESHOLD, replyInFlight, sameKeywords, scoreLine, sessionCounts, sessionParams, toScoutFeed, type RepostChoice, type ScoutFeed } from "./logic";
import { ReplyBox } from "./ReplyBox";
import { emptySessionHelp, modelHelp, type HelpStep } from "./scoutHelp";
import { ScoutHelpNotice } from "./ScoutHelpNotice";
import type { Go } from "../lib/place";
import type { CompletionStatus, EmptyReason, ModelProblem, QueueItem, ScoutProgress, SessionView } from "./types";
import { btn, btnGhost, btnPrimary, input, muted, Notice } from "./ui";

interface Props {
  startOpen: boolean;
  go: Go;
  onFinishSetup?: () => void;
}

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
  const [selected, setSelected] = useState(0);
  const [busy, setBusy] = useState(false);
  const [setup, setSetup] = useState(startOpen);
  const [startError, setStartError] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [completion, setCompletion] = useState<CompletionStatus>({ scoring: true, drafting: true, browser_navigation: true, drafting_problem: null, scoring_problem: null });
  const [last, setLast] = useState<SessionView>();
  const [helping, setHelping] = useState(false);
  const [draftRound, setDraftRound] = useState(0);
  const [quoteTurns, setQuoteTurns] = useState<Record<string, number>>({});
  const [reposted, setReposted] = useState<Record<string, boolean>>({});
  const [repostBusy, setRepostBusy] = useState<Record<string, boolean>>({});
  const remembered = useRef(false);
  const stoppingRef = useRef(false);
  const reloadSeq = useRef(0);
  const [sessionId, setSessionId] = useState<string | null>(null);
  const [sessionTarget, setSessionTarget] = useState(DEFAULT_TARGET);

  const refreshQueue = useCallback(() => void p3.scoutQueue().then(setQueue).catch(() => undefined), []);
  const refreshCompletion = useCallback(() => void p3.completionStatus().then(setCompletion).catch(() => undefined), []);
  const showModelProblem = useCallback((problem: ModelProblem) => setCompletion((c) => ({ ...c, drafting_problem: problem })), []);
  const visible = queue.filter((item) => item.draft_status !== "published" && !replyInFlight(item.draft_status));

  const reload = useCallback(async () => {
    const seq = ++reloadSeq.current;
    const [status, q, comp] = await Promise.all([p3.scoutStatus(), p3.scoutQueue(), p3.completionStatus()]);
    if (seq !== reloadSeq.current) return;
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
    setSelected((i) => Math.min(i, Math.max(0, q.filter((item) => item.draft_status !== "published" && !replyInFlight(item.draft_status)).length - 1)));
  }, []);

  const read = useCallback(async () => {
    try {
      const [{ niche_topics }] = await Promise.all([api.getPreferences(), reload()]);
      setNiches(niche_topics);
      setReadError(null);
    } catch (e) {
      setReadError(errorText(e));
    }
  }, [reload]);

  useEffect(() => {
    void read();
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
  }, [read, reload, refreshQueue, refreshCompletion]);

  const openSetup = () => {
    setStartError(null);
    setKeywords(null);
    setSetup(true);
  };

  const needsKeywords = feed === "keywords" && keywords.length === 0;

  useEffect(() => {
    if (!running) setWaiting(false);
  }, [running]);

  const start = async () => {
    if (needsKeywords) return;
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

  const dismiss = useCallback(async (item: QueueItem, reason: string) => {
    await p3.scoutDismiss(item.evaluation_id, reason);
    setQueue((q) => q.filter((x) => x.evaluation_id !== item.evaluation_id));
  }, []);

  const quoteInstead = async (id: string) => {
    setError(null);
    try {
      const draft = await p3.draftOpen(id);
      await p3.draftSetMode(draft.id, "quote");
      setQuoteTurns((turns) => ({ ...turns, [id]: (turns[id] ?? 0) + 1 }));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const chooseRepost = async (item: QueueItem, choice: RepostChoice) => {
    const id = item.evaluation_id;
    if (choice === "quote") {
      await quoteInstead(id);
      return;
    }
    const undo = Boolean(reposted[id]);
    setError(null);
    setRepostBusy((b) => ({ ...b, [id]: true }));
    try {
      const r = await p3.engage(item.post.observed_id, "repost", undo);
      if (!r.ok) throw new Error("Didn't repost");
      setReposted((m) => ({ ...m, [id]: !undo }));
    } catch (e) {
      setError(e instanceof Error && e.message === "Didn't repost" ? e.message : "Didn't repost");
    } finally {
      setRepostBusy((b) => ({ ...b, [id]: false }));
    }
  };

  const focusCard = (i: number) => {
    setSelected(i);
    document.getElementById(`scout-card-${i}`)?.scrollIntoView({ block: "center", behavior: "smooth" });
  };

  useShortcuts((a) => {
    if (a === "next") focusCard(Math.min(visible.length - 1, selected + 1));
    else if (a === "prev") focusCard(Math.max(0, selected - 1));
    else if (a === "dismiss" && visible[selected]) void dismiss(visible[selected], "other");
    else if (a === "open" && visible[selected]) document.querySelector<HTMLElement>(`#scout-card-${selected} textarea`)?.focus();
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
      {loaded && readError && <ReadFailure what="the posts of Scout" error={readError} reload={read} />}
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
              <button type="button" data-testid="scout-confirm-start" className={btnPrimary} onClick={start} disabled={busy || needsKeywords}>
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
        <NotRead what="the posts of Scout" error={readError} reload={read} />
      ) : visible.length === 0 ? (
        <EmptyBlock title={running ? "Looking for posts" : "No posts to answer"}>{running ? "Good posts show up here while Scout reads." : "Start Scout. It reads X for you and shows the posts worth an answer."}</EmptyBlock>
      ) : (
        <ul className="divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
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
                onSelect={() => setSelected(i)}
                onRepostChoice={(choice) => void chooseRepost(item, choice)}
                reposted={Boolean(reposted[item.evaluation_id])}
                repostBusy={Boolean(repostBusy[item.evaluation_id])}
              >
                <ReplyBox
                  key={`${quoteTurns[item.evaluation_id] ?? 0}-${draftRound}`}
                  item={item}
                  canDraft={completion.drafting}
                  autoDraft={!completion.drafting_problem}
                  onModelProblem={showModelProblem}
                  onDismiss={(reason) => void dismiss(item, reason)}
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
