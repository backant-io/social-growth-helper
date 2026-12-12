import type { BrowserInfo } from "./types";

export interface BrowserNotice {
  id: "chrome-version" | "window-placement" | "x-login";
  text: string;
}

/** Warnings shown above the browser controls: unsupported Chrome version (BRW-15), Wayland placement (BRW-14), and missing X login. */
export function browserNotices(info: BrowserInfo): BrowserNotice[] {
  const notices: BrowserNotice[] = [];
  const check = info.version_check;
  if (check && check.status !== "ok" && check.warning) {
    notices.push({ id: "chrome-version", text: check.warning });
  }
  if (info.placement_hint) {
    notices.push({ id: "window-placement", text: info.placement_hint });
  }
  if (!info.x_logged_in) {
    notices.push({
      id: "x-login",
      text: "Log in to X in the app window once. Scout needs that login.",
    });
  }
  return notices;
}
