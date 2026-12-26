import { useState } from "react";
import { btn, btnPrimary, danger, EmptyBlock, input, list, LoadingBlock, Modal, muted, Page, PageHeader } from "../../components/ui";
import { learningApi } from "../../learning/api";
import { api } from "../../lib/api";
import { creatorApi } from "../../lib/creatorApi";
import { queueIsDue } from "../../lib/creator";
import { errorText } from "../../lib/errors";
import { growthApi } from "../../lib/growthApi";
import { inboxApi, postAsQueueItem } from "../../lib/inboxApi";
import type { Go } from "../../lib/place";
import { ignoreClicksAfterAMove } from "../../lib/steadyClicks";
import { todayApi, type FollowUp, type TodaySummary } from "../../lib/todayApi";
import { useLoaded, WINDOW_FOCUS } from "../../lib/useLoaded";
import { p3 } from "../../phase3/api";
import { ReplyBox } from "../../phase3/ReplyBox";
import { doneLine, nextActions, recentPosts, type NextStep } from "./nextActions";
import { Progress } from "./Progress";

const EVENTS = ["publish:update", "scout:finished", "growth:first_hour", "inbox:updated", "analytics:updated", WINDOW_FOCUS];
const SETUP_EVENTS = [WINDOW_FOCUS];

const loadSummary = () => todayApi().summary();
const loadInbox = () => inboxApi().list();
const loadQueue = () => creatorApi().queueList();
const loadScout = () => p3.scoutQueue();
const loadSession = () => p3.scoutStatus();
const loadCompletion = () => p3.completionStatus();
const loadBrowser = () => api.browserInfo();
const loadWorked = () => growthApi().whatWorked();
const loadSuggestions = () => learningApi.proposedCount();

interface Offer {
  followUp: FollowUp;
  postText: string;
}

async function findFollowUp(): Promise<Offer | null> {
  const { worked } = await growthApi().whatWorked();
  for (const post of recentPosts(worked)) {
    const followUp = await todayApi().followUp(post.platform_post_id);
    if (followUp) return { followUp, postText: post.text };
  }
  return null;
}

const loadOffer = async () => ({ offer: await findFollowUp() });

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

function FollowUpDialog({ offer: { followUp, postText }, canDraft, onClose }: { offer: Offer; canDraft: boolean; onClose: () => void }) {
  const [error, setError] = useState<string | null>(null);
  const skip = () =>
    void todayApi()
      .skipFollowUp(followUp)
      .then(onClose)
      .catch((e) => setError(errorText(e)));
  const item = postAsQueueItem({ id: followUp.draft_id, handle: "you", name: null, avatarUrl: null, text: postText, postedAt: null, url: "", draftId: followUp.draft_id, draftText: followUp.text });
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
      <p className={`mb-3 line-clamp-3 text-sm ${muted}`}>{postText}</p>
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
  const queue = useLoaded(loadQueue, EVENTS);
  const scout = useLoaded(loadScout, EVENTS);
  const session = useLoaded(loadSession, EVENTS);
  const completion = useLoaded(loadCompletion, SETUP_EVENTS);
  const browser = useLoaded(loadBrowser, SETUP_EVENTS);
  const worked = useLoaded(loadWorked, EVENTS);
  const suggestions = useLoaded(loadSuggestions);
  const followUp = useLoaded(loadOffer, EVENTS);
  const [isEditingGoals, setEditingGoals] = useState(false);
  const [openOffer, setOpenOffer] = useState<Offer | null>(null);
  const [error, setError] = useState<string | null>(null);

  const reads = [summary, inbox, queue, scout, session, completion, browser, worked, suggestions, followUp];
  const isLoading = [inbox, queue, scout, session, completion].some(({ value, error: failure }) => value === null && failure === null);
  const readProblem = reads.find(({ error: failure }) => failure)?.error;
  const problem = error ?? readProblem;
  const readAgain = () => reads.forEach(({ reload }) => void reload());
  const offer = followUp.value?.offer ?? null;
  const canDraft = completion.value?.drafting ?? false;

  if (isLoading || !summary.value) {
    return (
      <Page>
        <PageHeader title="Today" />
        {problem ? (
          <p role="alert" className="flex flex-wrap items-center gap-3 text-sm">
            <span>{problem}</span>
            <button type="button" className={btn} onClick={readAgain}>
              Try again
            </button>
          </p>
        ) : (
          <LoadingBlock label="Loading your day" />
        )}
      </Page>
    );
  }

  const actions = nextActions({
    summary: summary.value,
    isSetupOpen,
    isSignedIn: browser.value?.x_logged_in ?? true,
    hasModel: completion.value?.drafting ?? true,
    waitingReplies: inbox.value?.filter((item) => item.status === "waiting").length ?? 0,
    isQueueDue: queueIsDue(queue.value ?? []),
    scoutPosts: scout.value?.length ?? null,
    isScouting: session.value?.running ?? false,
    bestPattern: worked.value?.patterns[0]?.text ?? null,
    followUpFor: offer?.postText ?? null,
    suggestions: suggestions.value ?? 0,
  });

  const run = (step: NextStep) => {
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
        void api.launchX().catch((e) => setError(errorText(e)));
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
      <section aria-labelledby="next" className="space-y-3">
        <h2 id="next" className="text-lg font-semibold">
          Next
        </h2>
        {problem && (
          <p role="alert" className="flex flex-wrap items-center gap-3 text-sm">
            <span className={danger}>{problem}</span>
            {readProblem && (
              <button type="button" className={btn} onClick={readAgain}>
                Try again
              </button>
            )}
          </p>
        )}
        {actions.length === 0 && !readProblem && <EmptyBlock title="Done for today">{doneLine(summary.value)}</EmptyBlock>}
        {actions.length > 0 && (
          <ol className={list}>
            {actions.map((action, index) => (
              <li key={action.id} className="flex items-center justify-between gap-6 py-4">
                <div className="min-w-0">
                  <p className="text-[15px] font-medium">{action.title}</p>
                  {action.detail && <p className={`mt-0.5 truncate text-sm ${muted}`}>{action.detail}</p>}
                </div>
                <button type="button" className={index === 0 ? btnPrimary : btn} onClick={() => run(action.step)}>
                  {action.button}
                </button>
              </li>
            ))}
          </ol>
        )}
      </section>
      {isEditingGoals && <GoalsDialog summary={summary.value} onClose={() => setEditingGoals(false)} onSaved={summary.reload} />}
      {openOffer && <FollowUpDialog offer={openOffer} canDraft={canDraft} onClose={closeOffer} />}
    </Page>
  );
}
