export const title = "Publishing a reply, a quote or an own post";

const busy = (v) => v.row === "queued" || v.row === "publishing";

export const state = (v) => {
  if (v.mode === "wrong") return "Sent in the wrong mode: a quote as a reply";
  if (v.copies > 1 && v.old) return "On X two times, because the old text was different";
  if (v.copies > 1) return "On X two times, because you said it was not there";
  if (busy(v)) {
    if (v.app === "closed") return "App closed in the middle";
    if (v.job === "none") return "Job is gone, the next look at the draft shows its result";
    if (v.job === "waiting") return "Waits for Chrome";
    if (v.job === "typing") return "Types the text in X";
    if (v.job === "stored") return "Stored: about to press Post";
    if (v.job === "seen") return "Saw the text on X";
    return "Pressed Post, looks for proof";
  }
  if (v.row === "didntPost") return "Didn't post";
  if (v.row === "posted") return v.copies ? "Posted" : "Posted, because you said it is there";
  if (v.row === "unknown") return v.old ? "Old row, not confirmed: the text can be different" : "Not confirmed yet: is it on X?";
  if (v.row === "discarded") return "Discarded";
  return "Draft (an own post can also wait in the post queue)";
};

export const group = (v) => {
  if (busy(v)) return "in progress";
  return v.row === "posted" || v.row === "discarded" ? "finished" : "waits for you";
};

export const colors = { "waits for you": "blue", "in progress": "yellow", finished: "teal" };

export const step = (action, from, to) => {
  switch (action) {
    case "OwnerHoldsPost":
      return "you put an own post in the queue";
    case "HeldTimeArrives":
      return "the planned time comes, the app does not post";
    case "OwnerClicksAgain":
      return "you press Publish again, the app refuses";
    case "OwnerPublishes":
      return from.row === "draft" ? "you press Publish" : "you press Try again";
    case "OwnerSaysItIsOnX":
      return from.copies ? "you say: it is on X" : "you say: it is on X, but it is not";
    case "OwnerSaysItIsNotOnX":
      return "you say: it is not on X, post again";
    case "OwnerDiscardsOldText":
      return "you discard it [old row]";
    case "PageForgetsTheRow":
      return "its page hides it, the list still shows it";
    case "PausedBeforeTheClick":
      return "you press Pause everything, the app does not click";
    case "ChromeDoesNotStart":
      return "Chrome does not start";
    case "WorkerStarts":
      return "Chrome is ready";
    case "StopsBeforePost":
      return "the app stops before it presses Post";
    case "StoresTheClick":
      return "the app stores that it will press Post";
    case "PressesPost":
      return "the app presses Post";
    case "SeesPost":
      return "the app sees the post link, the post or the success message";
    case "SeesNoProof":
      return "no proof, an error, Pause everything, or Chrome closes";
    case "StoresPosted":
      return "the app stores the result";
    case "ResultIsNotStored":
      return "the result cannot be stored, or the job stops";
    case "AppReadsTheDraft":
      return "the app reads the draft again";
    case "AppStops":
      return "the app crashes or quits";
    case "AppStarts":
      return "you start the app again";
  }
};
