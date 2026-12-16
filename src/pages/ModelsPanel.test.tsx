import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { ClaudeCliDetection } from "../lib/providerSignIn";
import { ClaudeCliStatus, XaiSignInStatus } from "./ModelsPanel";

const DETECTED: ClaudeCliDetection = {
  state: "installed_ready",
  binary_path: "/opt/homebrew/bin/claude",
  version: "2.1.0",
  supports_safe_mode: true,
  auth_detail: "Signed in via `claude login`.",
  personal_use_notice: "",
};

describe("Detect Claude Code", () => {
  it("shows where Claude Code is and that it is signed in", () => {
    const html = renderToStaticMarkup(<ClaudeCliStatus detection={DETECTED} />);
    expect(html).toContain("Found /opt/homebrew/bin/claude (2.1.0). Signed in via `claude login`.");
  });

  it("tells the user to sign in when Claude Code is signed out", () => {
    const signedOut: ClaudeCliDetection = { ...DETECTED, state: "installed_logged_out", version: null, auth_detail: "Run `claude login` in your terminal." };
    const html = renderToStaticMarkup(<ClaudeCliStatus detection={signedOut} />);
    expect(html).toContain("Found /opt/homebrew/bin/claude (unknown version). Run `claude login` in your terminal.");
  });

  it("shows the reason when Claude Code is missing", () => {
    const missing: ClaudeCliDetection = { ...DETECTED, state: "missing", binary_path: null, version: null, auth_detail: "Claude Code CLI was not found on PATH." };
    const html = renderToStaticMarkup(<ClaudeCliStatus detection={missing} />);
    expect(html).toContain("Claude Code CLI was not found on PATH.");
    expect(html).not.toContain("Found");
  });
});

describe("xAI sign-in", () => {
  it.each([
    [{ state: "authorized" }, "Signed in."],
    [{ state: "pending", slow_down: false }, "Still waiting for approval in your browser."],
    [{ state: "expired" }, "Sign-in expired. Start again."],
    [{ state: "denied" }, "Sign-in denied. Start again."],
  ] as const)("shows the result %o", (outcome, text) => {
    expect(renderToStaticMarkup(<XaiSignInStatus outcome={outcome} />)).toContain(text);
  });
});
