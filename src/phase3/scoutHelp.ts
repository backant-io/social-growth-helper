import type { ModelProblem, NextStep, SessionView } from "./types";

export type HelpStep = NextStep | { kind: "check_model"; accountId: string };

export interface ScoutHelp {
  message: string;
  label: string;
  step: HelpStep;
}

const SHOWN_BY_THE_X_BANNER = ["logged_out", "challenge", "suspended", "locked"];

export function stepLabel(step: HelpStep): string {
  switch (step.kind) {
    case "open_x":
      return "Open X";
    case "start_again":
      return "Start again";
    case "open_models":
      return "Open AI models";
    case "open_preferences":
      return "Open Settings";
    case "lower_limit":
      return `Lower the limit to ${step.limit}`;
    case "check_model":
      return "Try again";
  }
}

function help(message: string, step: HelpStep): ScoutHelp {
  return { message, label: stepLabel(step), step };
}

export function modelHelp(problem: ModelProblem): ScoutHelp {
  return help(problem.message, problem.fix === "try_again" ? { kind: "check_model", accountId: problem.account_id } : { kind: "open_models" });
}

export function emptySessionHelp(last: SessionView | undefined, queue: ReadonlyArray<{ session_id: string | null }>): ScoutHelp | null {
  if (!last?.why || SHOWN_BY_THE_X_BANNER.includes(last.ended_reason ?? "")) return null;
  if (queue.some((item) => item.session_id === last.id)) return null;
  return help(last.why.message, last.why.next);
}
