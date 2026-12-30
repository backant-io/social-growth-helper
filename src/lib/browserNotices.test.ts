import { describe, expect, it } from "vitest";
import { browserNotices } from "./browserNotices";
import type { BrowserInfo } from "./types";

const base: BrowserInfo = {
  install: null,
  problem: null,
  override_path: null,
  running: false,
  version_check: null,
  display_server: "x11",
  placement_hint: null,
  x_logged_in: true,
  profile_dir: "/tmp/sgh-browser-profiles/x-default",
};

describe("browserNotices", () => {
  it("is empty for a current Chrome on X11 or macOS when logged in", () => {
    const ok = { status: "ok" as const, version: "157.0.1.2", major: 157, min_tested_major: 140, warning: null };
    expect(browserNotices({ ...base, version_check: ok })).toEqual([]);
  });

  it("warns when Chrome is older than the minimum tested version", () => {
    const old = { status: "too_old" as const, version: "120.0.1.2", major: 120, min_tested_major: 140, warning: "Chrome 120.0.1.2 is older" };
    expect(browserNotices({ ...base, version_check: old })).toEqual([{ id: "chrome-version", text: "Chrome 120.0.1.2 is older" }]);
  });

  it("shows the Wayland hint without treating it as an error", () => {
    const n = browserNotices({ ...base, display_server: "wayland", placement_hint: "You are on Wayland" });
    expect(n).toEqual([{ id: "window-placement", text: "You are on Wayland" }]);
  });

  it("asks for an X login when the managed profile has none", () => {
    const n = browserNotices({ ...base, x_logged_in: false });
    expect(n).toEqual([{ id: "x-login", text: "Sign in to X one time in the X window. Scout needs it." }]);
  });

  it("tells the user to sign in when the window is open", () => {
    const n = browserNotices({ ...base, x_logged_in: false, running: true });
    expect(n).toEqual([{ id: "x-login", text: "The X window is open. Sign in there." }]);
  });

  it("asks only for Chrome when there is no browser, because the login needs it", () => {
    const n = browserNotices({ ...base, x_logged_in: false, problem: "Install Google Chrome." });
    expect(n).toEqual([{ id: "no-browser", text: "Install Google Chrome." }]);
  });
});
