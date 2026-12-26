import { useState } from "react";
import { ReadFailure } from "../../components/ReadFailure";
import { btn, btnPrimary, danger, EmptyBlock, input, list, LoadingBlock, Modal, muted, Page, PageHeader } from "../../components/ui";
import { learningApi } from "../../learning/api";
import { api } from "../../lib/api";
import { queueIsDue } from "../../lib/creator";
import { checkModel } from "../../lib/checkModel";
import { errorText } from "../../lib/errors";
import { growthApi } from "../../lib/growthApi";
import { inboxApi, postAsQueueItem } from "../../lib/inboxApi";
import type { Go } from "../../lib/place";
import { ignoreClicksAfterAMove } from "../../lib/steadyClicks";
import { THREAD_EVENT } from "../../lib/threadProgress";
import { todayApi, type FollowUp, type TodaySummary } from "../../lib/todayApi";
import { EACH_30_SECONDS, useLoaded, WINDOW_FOCUS } from "../../lib/useLoaded";
import { p3 } from "../../phase3/api";
import { waitsForReply } from "../../phase3/logic";
import { ReplyBox } from "../../phase3/ReplyBox";
import { loadQueueToPost, ThreadsOnTheWay, useThreads } from "../write/ThreadsOnTheWay";
import { doneLine, nextActions, type NextAction } from "./nextActions";
import { Progress } from "./Progress";

const EVENTS = ["publish:update", "scout:finished", "growth:first_hour", "inbox:updated", "analytics:updated", WINDOW_FOCUS];
const QUEUE_EVENTS = [...EVENTS, THREAD_EVENT, EACH_30_SECONDS];
const SETUP_EVENTS = [WINDOW_FOCUS];

const loadSummary = () => todayApi().summary();
const loadInbox = () => inboxApi().list();
const loadScout = () => p3.scoutQueue();
const loadSession = () => p3.scoutStatus();
const loadCompletion = () => p3.completionStatus();
const loadBrowser = () => api.browserInfo();
const loadWorked = () => growthApi().whatWorked();
const loadSuggestions = () => learningApi.proposedCount();

const loadOffer = async () => ({ offer: await todayApi().followUp() });

function GoalsDialog({ summary, onClose, onSaved }: { summary: TodaySummary; onClose: () => void; onSaved: () => Promise<void> }) {
  const [replies, setReplies] = useState(summary.reply_goal);
  const [posts, setPosts] = useState(summary.post_goal);
  const [error, setError] = useState<string | null>(null);
  const isValid = [replies, posts].every((goal) => Number.isInteger(goal) && goal >= 0 && goal <= 100);
  const save = () =>
    void todayApi()
      .setGoals(replies, posts)
      .then(onSaved)
      .then(onClose)
      .catch((e) => setError(errorText(e)));
  return (
    <Modal
      title="Your goals for one day"
      onClose={onClose}
      actions={
        <>
          <button type="button" className={btn} onClick={onClose}>
            Cancel
          </button>
          <button type="submit" form="goals" className={btnPrimary} disabled={!isValid}>
            Save
          </button>
        </>
      }
    >
      <form
        id="goals"
        className="flex gap-6 text-sm"
        onSubmit={(e) => {
          e.preventDefault();
          save();
        }}
      >
        <label>
          <span className={`mb-1 block ${muted}`}>Replies</span>
          <input data-autofocus type="number" min={0} max={100} className={`${input} w-24`} value={replies} onChange={(e) => setReplies(e.target.valueAsNumber)} />
        </label>
        <label>
          <span className={`mb-1 block ${muted}`}>Posts</span>
          <input type="number" min={0} max={100} className={`${input} w-24`} value={posts} onChange={(e) => setPosts(e.target.valueAsNumber)} />
        </label>
      </form>
      {error && <p className={`mt-3 text-sm ${danger}`}>{error}</p>}
    </Modal>
  );
}

function FollowUpDialog({ followUp, canDraft, onClose }: { followUp: FollowUp; canDraft: boolean; onClose: () => void }) {
  const [error, setError] = useState<string | null>(null);
  const skip = () =>
    void todayApi()
      .skipFollowUp(followUp)
      .then(onClose)
      .catch((e) => setError(errorText(e)));
  const item = postAsQueueItem({ id: followUp.draft_id, handle: "you", name: null, avatarUrl: null, text: followUp.post_text, media: [], postedAt: null, url: "", draftId: followUp.draft_id, draftText: followUp.text });
  return (
    <Modal
      title="Reply under your post"
      wide
      onClose={onClose}
      actions={
        <button type="button" className={btn} onClick={onClose}>
          Close
        </button>
      }
    >
      <p className={`mb-3 line-clamp-3 text-sm ${muted}`}>{followUp.post_text}</p>
      <div ref={ignoreClicksAfterAMove}>
        <ReplyBox item={item} canDraft={canDraft} isOwnPost openDraft={() => todayApi().openFollowUp(followUp, item)} onDismiss={skip} onChanged={() => undefined} />
      </div>
      {error && (
        <p role="alert" className={`mt-3 text-sm ${danger}`}>
          {error}
        </p>
      )}
    </Modal>
  );
}

export function TodayPage({ go, isSetupOpen, onSetup }: { go: Go; isSetupOpen: boolean; onSetup: () => void }) {
  const summary = useLoaded(loadSummary, EVENTS);
  const inbox = useLoaded(loadInbox, EVENTS);
  const queue = useLoaded(loadQueueToPost, QUEUE_EVENTS);
  const threads = useThreads();
  const scout = useLoaded(loadScout, EVENTS);
  const session = useLoaded(loadSession, EVENTS);
  const completion = useLoaded(loadCompletion, SETUP_EVENTS);
  const browser = useLoaded(loadBrowser, SETUP_EVENTS);
  const worked = useLoaded(loadWorked, EVENTS);
  const suggestions = useLoaded(loadSuggestions);
  const followUp = useLoaded(loadOffer, EVENTS);
  const [isEditingGoals, setEditingGoals] = useState(false);
  const [openOffer, setOpenOffer] = useState<FollowUp | null>(null);
  const [busyActions, setBusyActions] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);

  const reads = [summary, inbox, queue, threads, scout, session, completion, browser, worked, suggestions, followUp];
  const isLoading = [inbox, queue, scout, session, completion].some(({ value, error: failure }) => value === null && failure === null);
  const readError = reads.find(({ error: failure }) => failure)?.error;
  const readAgain = () => reads.forEach(({ reload }) => void reload());
  const offer = followUp.value?.offer ?? null;
  const canDraft = completion.value?.drafting ?? false;

  if (isLoading || !summary.value) {
    return (
      <Page>
        <PageHeader title="Today" />
        {readError ? <ReadFailure what="your day" error={readError} reload={readAgain} /> : <LoadingBlock label="Loading your day" />}
      </Page>
    );
  }

  const actions = nextActions({
    summary: summary.value,
    isSetupOpen,
    isSignedIn: browser.value?.x_logged_in ?? true,
    isXOpen: browser.value?.running ?? false,
    hasModel: completion.value?.drafting ?? true,
    modelProblem: completion.value?.drafting_problem ?? null,
    waitingReplies: inbox.value?.filter((item) => item.status === "waiting").length ?? 0,
    isQueueDue: queueIsDue(queue.value ?? []),
    scoutPosts: scout.value?.filter(waitsForReply).length ?? null,
    isScouting: session.value?.running ?? false,
    bestPattern: worked.value?.patterns[0]?.text ?? null,
    followUpFor: offer?.post_text ?? null,
    suggestions: suggestions.value ?? 0,
  });

  const wait = async (id: string, work: () => Promise<unknown>) => {
    setBusyActions((busy) => [...busy, id]);
    try {
      await work();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusyActions((busy) => busy.filter((other) => other !== id));
    }
  };
  const run = ({ id, step }: NextAction) => {
    setError(null);
    switch (step.kind) {
      case "go":
        go(step.place);
        return;
      case "setup":
        onSetup();
        return;
      case "follow-up":
        setOpenOffer(offer);
        return;
      case "sign-in":
        void wait(id, () => api.launchX().then(browser.reload));
        return;
      case "check-model":
        void wait(id, () => checkModel(step.accountId).then(completion.reload));
    }
  };
  const closeOffer = () => {
    setOpenOffer(null);
    void followUp.reload();
  };

  return (
    <Page>
      <PageHeader title="Today" />
      <Progress summary={summary.value} onEditGoals={() => setEditingGoals(true)} />
      <ThreadsOnTheWay threads={threads} />
      <section aria-labelledby="next" className="space-y-3">
        <h2 id="next" className="text-lg font-semibold">
          Next
        </h2>
        {readError && <ReadFailure what="all parts of your day" error={readError} reload={readAgain} />}
        {error && (
          <p role="alert" className={`text-sm ${danger}`}>
            {error}
          </p>
        )}
        {actions.length === 0 && !readError && <EmptyBlock title="Done for today">{doneLine(summary.value)}</EmptyBlock>}
        {actions.length > 0 && (
          <ol className={list}>
            {actions.map((action, index) => (
              <li key={action.id} className="flex items-center justify-between gap-6 py-4">
                <div className="min-w-0">
                  <p className="text-[15px] font-medium">{action.title}</p>
                  {action.detail && <p className={`mt-0.5 line-clamp-2 text-sm ${muted}`}>{action.detail}</p>}
                </div>
                <button type="button" className={index === 0 ? btnPrimary : btn} disabled={busyActions.includes(action.id)} onClick={() => run(action)}>
                  {busyActions.includes(action.id) ? "One moment…" : action.button}
                </button>
              </li>
            ))}
          </ol>
        )}
      </section>
      {isEditingGoals && <GoalsDialog summary={summary.value} onClose={() => setEditingGoals(false)} onSaved={summary.reload} />}
      {openOffer && <FollowUpDialog followUp={openOffer} canDraft={canDraft} onClose={closeOffer} />}
    </Page>
  );
}
