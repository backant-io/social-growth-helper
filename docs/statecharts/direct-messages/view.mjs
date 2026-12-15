export const title = "Automatic direct messages";

export const state = (v) => {
  if (v.row === "discarded") return "Discarded";
  if (v.row === "confirmed") return "Confirmed and off the list. The app has no code that sends it";
  if (v.row === "sending") {
    if (v.app === "closed") return "App closed, the message is stored as sending";
    return v.job ? "Sending" : "Stored as sending for ever, not in the list";
  }
  if (v.dialog === "fresh") return "The app asks: Send this DM?";
  if (v.dialog === "old") return "The question shows an old text";
  return v.row === "failed" ? "Didn't send, back in the review list" : "Draft in the review list";
};

export const group = (v) =>
  v.row === "sending" ? "in progress" : v.row === "draft" || v.row === "failed" ? "waits for you" : "finished";

export const colors = { "waits for you": "blue", "in progress": "yellow", finished: "teal" };

const words = {
  OwnerOpensConfirmation: "you press Send in the list",
  OwnerGoesBack: "you go back",
  TextChangesBehindConfirmation: "the text changes",
  OwnerDiscards: "you discard it",
  OwnerClicksSend: "you press Send in the question",
  AppConfirms: "the app stores your confirmation",
  AppStops: "the app crashes or quits",
  AppStarts: "you start the app again",
};
export const step = (action, from) =>
  action === "OwnerClicksSend" && from.dialog === "old"
    ? "you press Send, the app refuses the old text"
    : words[action];
