import type { OwnPost } from "../../lib/growth";
import type { Place } from "../../lib/place";
import type { TodaySummary } from "../../lib/todayApi";
import { X_WINDOW_OPEN } from "../../lib/browserNotices";
import { stepLabel } from "../../phase3/scoutHelp";
import type { ModelProblem } from "../../phase3/types";

export interface TodayInput {
  summary: TodaySummary;
  isSetupOpen: boolean;
  isSignedIn: boolean;
  isXOpen: boolean;
  hasModel: boolean;
  modelProblem: ModelProblem | null;
  waitingReplies: number;
  isQueueDue: boolean;
  scoutPosts: number;
  isScouting: boolean;
  bestPattern: string | null;
  followUpFor: string | null;
  suggestions: number;
}

export type NextStep = { kind: "go"; place: Place } | { kind: "setup" } | { kind: "sign-in" } | { kind: "check-model"; accountId: string } | { kind: "follow-up" };

export interface NextAction {
  id: string;
  title: string;
  detail: string | null;
  button: string;
  step: NextStep;
}

const SHOWN = 5;
const FOLLOW_UP_DAYS = 3;

const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

const SETUP: NextAction = { id: "setup", title: "Finish the setup", detail: "The app cannot read or post before that.", button: "Finish setup", step: { kind: "setup" } };

function brokenModel({ message, fix, account_id }: ModelProblem): NextAction {
  const action = { id: "model-problem", title: "The AI does not work", detail: message };
  if (fix === "try_again") return { ...action, button: stepLabel({ kind: "check_model", accountId: account_id }), step: { kind: "check-model", accountId: account_id } };
  return { ...action, button: stepLabel({ kind: "open_models" }), step: { kind: "go", place: { section: "settings", tab: "models" } } };
}

function accountActions({ isSignedIn, isXOpen, hasModel, modelProblem }: TodayInput): NextAction[] {
  const actions: NextAction[] = [];
  if (!isSignedIn) actions.push({ id: "sign-in", title: "Sign in to X", detail: isXOpen ? X_WINDOW_OPEN : "One time, in the X window of this app.", button: "Open the X window", step: { kind: "sign-in" } });
  if (hasModel && modelProblem) actions.push(brokenModel(modelProblem));
  if (!hasModel) actions.push({ id: "model", title: "Connect an AI", detail: "It drafts your replies and posts.", button: "Connect", step: { kind: "go", place: { section: "settings", tab: "models" } } });
  return actions;
}

function replyActions({ summary, waitingReplies, scoutPosts, isScouting }: TodayInput): NextAction[] {
  const actions: NextAction[] = [];
  if (waitingReplies > 0) actions.push({ id: "inbox", title: `${count(waitingReplies, "person waits", "people wait")} for your answer`, detail: null, button: "Answer", step: { kind: "go", place: { section: "inbox", tab: "replies" } } });
  const open = summary.reply_goal - summary.replies_today;
  if (open <= 0) return actions;
  const goal = `${count(open, "reply", "replies")} to your goal`;
  if (scoutPosts > 0) actions.push({ id: "scout", title: `Reply to ${count(scoutPosts, "post", "posts")} from Scout`, detail: goal, button: "Reply", step: { kind: "go", place: { section: "scout", setup: false } } });
  else if (isScouting) actions.push({ id: "scout-running", title: "Scout looks for posts to reply to", detail: goal, button: "Open Scout", step: { kind: "go", place: { section: "scout", setup: false } } });
  else actions.push({ id: "scout-start", title: "Find posts to reply to", detail: goal, button: "Start scouting", step: { kind: "go", place: { section: "scout", setup: true } } });
  return actions;
}

function postActions({ summary, isQueueDue, bestPattern, followUpFor }: TodayInput): NextAction[] {
  const actions: NextAction[] = [];
  if (isQueueDue) actions.push({ id: "queue", title: "A post from your queue is ready", detail: null, button: "Open the queue", step: { kind: "go", place: { section: "write", tab: "queue" } } });
  else if (summary.posts_today < summary.post_goal) actions.push({ id: "write", title: "Write a post", detail: bestPattern, button: "Write", step: { kind: "go", place: { section: "write", tab: "write" } } });
  if (followUpFor !== null) actions.push({ id: "follow-up", title: "Add a reply under your strong post", detail: followUpFor, button: "Add a reply", step: { kind: "follow-up" } });
  return actions;
}

export function nextActions(input: TodayInput): NextAction[] {
  if (input.isSetupOpen) return [SETUP];
  const learning: NextAction[] = input.suggestions
    ? [{ id: "suggestions", title: `${count(input.suggestions, "suggestion", "suggestions")} for your voice`, detail: null, button: "Review", step: { kind: "go", place: { section: "voice", tab: "suggestions" } } }]
    : [];
  return [...accountActions(input), ...replyActions(input), ...postActions(input), ...learning].slice(0, SHOWN);
}

export function recentPosts(posts: OwnPost[], now: number = Date.now()): OwnPost[] {
  const isRecent = ({ posted_at }: OwnPost) => posted_at !== null && now - Date.parse(posted_at) <= FOLLOW_UP_DAYS * 86_400_000;
  return posts.filter(isRecent).sort((a, b) => (b.score ?? 0) - (a.score ?? 0));
}

export function doneLine({ replies_today, posts_today }: TodaySummary): string {
  return `You sent ${count(replies_today, "reply", "replies")} and ${count(posts_today, "post", "posts")} today. Come back tomorrow.`;
}
