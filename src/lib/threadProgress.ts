export type PartState = { kind: "waits" } | { kind: "goes_out" } | { kind: "on_x"; url: string | null } | { kind: "not_confirmed" } | { kind: "failed"; reason: string | null } | { kind: "not_sent" };

export interface ThreadPart {
  draft_id: string;
  state: PartState;
}

export interface ThreadProgress {
  parts: ThreadPart[];
}

export const THREAD_EVENT = "publish:thread";

export function goesOutNow({ parts }: ThreadProgress): boolean {
  return parts.some(({ state }) => state.kind === "waits" || state.kind === "goes_out");
}

export function partWords(state: PartState): string {
  switch (state.kind) {
    case "waits":
      return "Waits";
    case "goes_out":
      return "Goes out now";
    case "on_x":
      return "On X";
    case "not_confirmed":
      return "Not confirmed yet";
    case "failed":
      return `Didn't post: ${state.reason ?? "X did not accept it."}`;
    case "not_sent":
      return "Not sent";
  }
}
