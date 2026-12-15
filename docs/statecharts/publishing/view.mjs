export const title = "Publishing a reply, a quote or an own post";

const busy = (v) => v.row === "queued" || v.row === "publishing";

export const state = (v) => {
  if (v.copies > 1) return "On X two times";
  if (busy(v)) {
    if (v.app === "closed") return "App closed in the middle";
    if (v.job === "none") return "Shows Checking, but nothing works on it";
    if (v.job === "waiting") return "Waits for Chrome";
    if (v.job === "typing") return "Types the text in X";
    return "Pressed Post, looks for the result";
  }
  if (v.row === "didntPost") return v.copies ? "Shows Didn't post, but it is on X" : "Didn't post";
  if (v.row === "posted") return v.copies ? "Posted" : "Shows Posted, but it is not on X";
  if (v.row === "unknown") return "Not confirmed yet";
  return "Draft (an own post can also wait in the post queue)";
};

export const group = (v) => {
  if (busy(v)) return "in progress";
  return v.row === "posted" ? "finished" : "waits for you";
};

export const colors = { "waits for you": "blue", "in progress": "yellow", finished: "teal" };

export const step = (action, from, to) => {
  switch (action) {
    case "OwnerHoldsPost":
      return "you put an own post in the queue";
    case "HeldTimeArrives":
      return "the planned time comes, the app does not post";
    case "OwnerClicksAgain":
      return "you press Publish a second time, the app refuses";
    case "OwnerPublishes":
      return from.row === "draft" ? "you press Publish" : "you press Try again or Post again";
    case "OwnerReopens":
      return "you see on X that it is not there, you press Post again [own post]";
    case "ChromeDoesNotStart":
      return "Chrome does not start";
    case "WorkerStarts":
      return "Chrome is ready";
    case "StopsBeforePost":
      return "the app stops before it presses Post";
    case "FindsEarlierReply":
      return "the app finds your earlier reply [reply]";
    case "PressesPost":
      return to.copies > 1 ? "the app presses Post again [quote or own post]" : "the app presses Post";
    case "ChromeFailsDuringClick":
      return to.copies > 1 ? "the app presses Post again [quote or own post]" : "Chrome fails during the click";
    case "SeesPost":
      return "the app sees the result";
    case "BoxClosesWithoutPost":
      return "X closes the box but does not post [quote or own post]";
    case "OwnerPausesAfterPost":
      return "you press Pause everything [reply or quote]";
    case "SeesNoResult":
      return "the app sees no result, or Chrome closes";
    case "AppStops":
      return busy(from) && from.job === "none" && from.copies < 2 ? null : "the app crashes or quits";
    case "AppStarts":
      return from.kind === "post" ? "you start the app again [own post]" : "you start the app again [reply or quote]";
  }
};
