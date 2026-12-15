export const title = "Publishing a reply, a quote or an own post";

const busy = (v) => v.row === "queued" || v.row === "publishing";

export const state = (v) => {
  if (v.copies > 1) return "On X two times";
  if (busy(v)) {
    if (v.app === "closed") return "App closed in the middle";
    if (v.job === "none") return "Shows Checking, but nothing works on it";
    if (v.job === "waiting") return "Waits for Chrome";
    if (v.job === "looking") return "Looks on X for the earlier text";
    if (v.job === "typing") return "Types the text in X";
    if (v.job === "stored") return "Stored: about to press Post";
    if (v.job === "seen") return "Saw the text on X";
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
      return "you press Post again [own post]";
    case "ChromeDoesNotStart":
      return to.row === "didntPost" ? "Chrome does not start" : "Chrome does not start [earlier result unknown]";
    case "WorkerStarts":
      return to.job === "looking" ? "Chrome is ready [earlier result unknown]" : "Chrome is ready";
    case "FindsEarlierText":
      return "the app finds the text";
    case "EarlierTextIsNotThere":
      return "the text is not there";
    case "CannotLook":
      return "the app cannot look, it does not post";
    case "StopsBeforePost":
      return "the app stops before it presses Post";
    case "StoresTheClick":
      return "the app stores that it will press Post";
    case "PressesPost":
      return to.copies > 1 ? "the app presses Post again" : "the app presses Post";
    case "SeesPost":
      return "the app sees the post link, the post or the success message";
    case "SeesNoProof":
      return "no proof, an error, Pause everything, or Chrome closes";
    case "StoresPosted":
      return "the app stores the result";
    case "AppStops":
      return "the app crashes or quits";
    case "AppStarts":
      return "you start the app again";
  }
};
