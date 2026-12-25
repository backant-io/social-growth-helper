import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { p3 } from "./api";
import { emptySessionHelp, modelHelp } from "./scoutHelp";
import { ScoutHelpNotice } from "./ScoutHelpNotice";
import type { EmptyReason, SessionView } from "./types";

const lowerLimit: EmptyReason = { message: "Scout found no good post, because the best of 25 has a score of 71 and your limit is 72.", next: { kind: "lower_limit", limit: 70 } };

function session(why: EmptyReason | null, endedReason = "duration"): SessionView {
  return { id: "s9", started_at: "", ended_at: "", ended_reason: endedReason, max_duration_sec: 60, max_posts: 20, stop_after_queued: null, threshold: 72, posts_scanned: 25, posts_queued: 0, summary: null, why };
}

describe("help after a session without posts", () => {
  it("shows one sentence and one button", () => {
    const help = emptySessionHelp(session(lowerLimit), [{ session_id: "older" }]);
    expect(help).toEqual({ message: lowerLimit.message, label: "Lower the limit to 70", step: { kind: "lower_limit", limit: 70 } });
    const html = help ? renderToStaticMarkup(<ScoutHelpNotice help={help} busy={false} onStep={() => undefined} />) : "";
    expect(html).toContain(lowerLimit.message);
    expect(html.match(/<button/g)).toHaveLength(1);
  });

  it("goes away when the session has posts in the queue", () => {
    expect(emptySessionHelp(session(lowerLimit), [{ session_id: "s9" }])).toBeNull();
    expect(emptySessionHelp(session(null), [])).toBeNull();
    expect(emptySessionHelp(undefined, [])).toBeNull();
  });

  it("does not repeat what the X banner says", () => {
    const loggedOut: EmptyReason = { message: "Scout stopped because you are logged out of X.", next: { kind: "open_x" } };
    expect(emptySessionHelp(session(loggedOut, "logged_out"), [])).toBeNull();
    expect(emptySessionHelp(session({ message: "X did not show a post to Scout.", next: { kind: "open_x" } }), [])?.label).toBe("Open X");
  });
});

describe("help when no model works", () => {
  it("opens the models for a sign-in and checks again for a short failure", () => {
    expect(modelHelp({ message: "Claude needs a new sign-in or API key.", fix: "open_models", account_id: "a" }).step).toEqual({ kind: "open_models" });
    expect(modelHelp({ message: "Claude does not answer.", fix: "try_again", account_id: "a" })).toEqual({ message: "Claude does not answer.", label: "Try again", step: { kind: "check_model", accountId: "a" } });
  });
});

describe("preview of an empty session", () => {
  it("explains the session, and the lower limit shows its best post", async () => {
    await p3.scoutStart({ feed_source: "for_you", max_duration_sec: 60, max_posts: 20, stop_after_queued: 1, threshold: 72 });
    await p3.scoutStop();
    const before = await p3.scoutStatus();
    const help = emptySessionHelp(before.recent[0], await p3.scoutQueue());
    expect(help?.step).toEqual({ kind: "lower_limit", limit: 65 });
    await p3.setThreshold(65);
    expect(emptySessionHelp(before.recent[0], await p3.scoutQueue())).toBeNull();
  });
});
