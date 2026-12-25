import type { OwnPost } from "../../lib/growth";
import type { Place } from "../../lib/place";
import type { TodaySummary } from "../../lib/todayApi";

export interface TodayInput {
  summary: TodaySummary;
  isSetupOpen: boolean;
  isSignedIn: boolean;
  hasModel: boolean;
  waitingReplies: number;
  isQueueDue: boolean;
  scoutPosts: number;
  bestPattern: string | null;
  strongPost: OwnPost | null;
  suggestions: number;
}

export type NextStep = { kind: "go"; place: Place } | { kind: "setup" } | { kind: "sign-in" } | { kind: "follow-up"; postId: string };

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

function setupActions({ isSetupOpen, isSignedIn, hasModel }: TodayInput): NextAction[] {
  if (isSetupOpen) return [{ id: "setup", title: "Finish the setup", detail: "The app cannot read or post before that.", button: "Finish setup", step: { kind: "setup" } }];
  const actions: NextAction[] = [];
  if (!isSignedIn) actions.push({ id: "sign-in", title: "Sign in to X", detail: "One time, in the X window of this app.", button: "Open the X window", step: { kind: "sign-in" } });
  if (!hasModel) actions.push({ id: "model", title: "Connect an AI", detail: "It drafts your replies and posts.", button: "Connect", step: { kind: "go", place: { section: "settings", tab: "models" } } });
  return actions;
}

function replyActions({ summary, waitingReplies, scoutPosts }: TodayInput): NextAction[] {
  const actions: NextAction[] = [];
  if (waitingReplies > 0) actions.push({ id: "inbox", title: `${count(waitingReplies, "person waits", "people wait")} for your answer`, detail: null, button: "Answer", step: { kind: "go", place: { section: "inbox", tab: "replies" } } });
  const open = summary.reply_goal - summary.replies_today;
  if (open <= 0) return actions;
  const goal = `${count(open, "reply", "replies")} to your goal`;
  if (scoutPosts > 0) actions.push({ id: "scout", title: `Reply to ${count(scoutPosts, "post", "posts")} from Scout`, detail: goal, button: "Reply", step: { kind: "go", place: { section: "scout", setup: false } } });
  else actions.push({ id: "scout-start", title: "Find posts to reply to", detail: goal, button: "Start Scout", step: { kind: "go", place: { section: "scout", setup: true } } });
  return actions;
}

function postActions({ summary, isQueueDue, bestPattern, strongPost }: TodayInput): NextAction[] {
  const actions: NextAction[] = [];
  if (isQueueDue) actions.push({ id: "queue", title: "A post from your queue is ready", detail: null, button: "Open the queue", step: { kind: "go", place: { section: "write", tab: "queue" } } });
  else if (summary.posts_today < summary.post_goal) actions.push({ id: "write", title: "Write a post", detail: bestPattern, button: "Write", step: { kind: "go", place: { section: "write", tab: "write" } } });
  if (strongPost) actions.push({ id: "follow-up", title: "Add a reply under your strong post", detail: strongPost.text, button: "Add a reply", step: { kind: "follow-up", postId: strongPost.platform_post_id } });
  return actions;
}

export function nextActions(input: TodayInput): NextAction[] {
  const learning: NextAction[] = input.suggestions
    ? [{ id: "suggestions", title: `${count(input.suggestions, "suggestion", "suggestions")} for your voice`, detail: null, button: "Review", step: { kind: "go", place: { section: "voice", tab: "suggestions" } } }]
    : [];
  return [...setupActions(input), ...replyActions(input), ...postActions(input), ...learning].slice(0, SHOWN);
}

export function strongRecentPost(posts: OwnPost[], now: number = Date.now()): OwnPost | null {
  const isRecent = ({ posted_at }: OwnPost) => posted_at !== null && now - Date.parse(posted_at) <= FOLLOW_UP_DAYS * 86_400_000;
  return posts.filter((post) => isRecent(post) && (post.score ?? 0) >= 2).sort((a, b) => (b.score ?? 0) - (a.score ?? 0))[0] ?? null;
}

export function doneLine({ replies_today, posts_today }: TodaySummary): string {
  return `You sent ${count(replies_today, "reply", "replies")} and ${count(posts_today, "post", "posts")} today. Come back tomorrow.`;
}
