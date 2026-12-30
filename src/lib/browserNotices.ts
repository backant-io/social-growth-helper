import type { BrowserInfo } from "./types";

export interface BrowserNotice {
  id: "no-browser" | "chrome-version" | "window-placement" | "x-login";
  text: string;
}

export const X_WINDOW_OPEN = "The X window is open. Sign in there.";

/** Warnings shown above the browser controls: unsupported Chrome version (BRW-15), Wayland placement (BRW-14), and missing X login. */
export function browserNotices(info: BrowserInfo): BrowserNotice[] {
  const notices: BrowserNotice[] = [];
  if (info.problem) notices.push({ id: "no-browser", text: info.problem });
  const check = info.version_check;
  if (check && check.status !== "ok" && check.warning) {
    notices.push({ id: "chrome-version", text: check.warning });
  }
  if (info.placement_hint) {
    notices.push({ id: "window-placement", text: info.placement_hint });
  }
  if (!info.x_logged_in && !info.problem) {
    notices.push({ id: "x-login", text: info.running ? X_WINDOW_OPEN : "Sign in to X one time in the X window. Scout needs it." });
  }
  return notices;
}
