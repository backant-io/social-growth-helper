import { homeOf, type Place, type SectionId } from "../lib/place";

export interface TourStep {
  id: SectionId;
  title: string;
  body: string;
  target: string;
  place: Place;
}

const step = (id: SectionId, title: string, body: string): TourStep => ({ id, title, body, target: `nav-${id}`, place: homeOf(id) });

export const TOUR_STEPS: TourStep[] = [
  step("today", "Start here each day", "Today shows how far you are and what to do next. Each line has one button."),
  step("scout", "Scout finds posts to reply to", "Scout reads X in its own Chrome window and picks posts that fit your topics. Each one has a draft reply. You edit it and you click Reply. The app sends nothing without your click."),
  step("write", "Write your own posts", "Type a post or a thread. You can also start from a template or from a post that did well. Post it now, or put it in the queue."),
  step("inbox", "Answer people who wrote to you", "Replies, mentions and messages wait here, each with a draft."),
  step("discover", "Find ideas", "Viral posts, saved posts and good profiles in your topics. One click starts your own draft."),
  step("analytics", "See what worked", "Your numbers, and which of your posts and replies did better than usual."),
  step("voice", "Sound like you", "Describe how you write and add examples. The app suggests changes from your edits. You decide on each one."),
  step("settings", "Connect X and an AI", "The app needs one sign-in to X and one AI. The setup does both now."),
];

export type SetupKind = "browser" | "providers" | "style";
export type WizardStep = { kind: "tour"; tourIndex: number } | { kind: "rules" | "preferences" | "ready" | SetupKind };

export function wizardOrder(rulesAcknowledged = false): WizardStep[] {
  return [
    ...TOUR_STEPS.map((_, tourIndex) => ({ kind: "tour" as const, tourIndex })),
    ...(rulesAcknowledged ? [] : [{ kind: "rules" as const }]),
    { kind: "preferences" },
    { kind: "browser" },
    { kind: "providers" },
    { kind: "style" },
    { kind: "ready" },
  ];
}

export const SETUP_STEP_COPY: Record<SetupKind, { title: string; intro: string }> = {
  browser: {
    title: "Sign in to X",
    intro: "The app uses your Chrome with its own profile. Open the X window and sign in one time.",
  },
  providers: {
    title: "Connect an AI",
    intro: "Select one. The app picks a good model for each task. The key stays on this computer.",
  },
  style: {
    title: "How do you write?",
    intro: "Two or three sentences are enough. The app drafts in this voice.",
  },
};

export interface SetupHint {
  done: boolean;
  text: string;
}

export function providerHint(providers: Array<{ status: string }>): SetupHint {
  const count = providers.filter((p) => p.status === "connected").length;
  return count > 0 ? { done: true, text: "Connected. A model is set for each task." } : { done: false, text: "Nothing is connected yet." };
}

export function browserHint(info: { install: unknown; running: boolean; x_logged_in: boolean } | null, rulesAcknowledged: boolean): SetupHint {
  if (!info) return { done: false, text: "Looking for Chrome…" };
  if (!info.install) return { done: false, text: "Chrome is not on this computer. Install Google Chrome, or set the path of a different browser below." };
  if (info.x_logged_in) return { done: true, text: "You are signed in to X." };
  if (!rulesAcknowledged) return { done: false, text: "Confirm the rules first, then sign in to X." };
  return { done: false, text: info.running ? "The X window is open. Sign in there." : "Chrome is ready. Open the X window and sign in." };
}
