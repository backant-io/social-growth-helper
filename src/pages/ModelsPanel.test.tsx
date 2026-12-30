import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api } from "../lib/api";
import type { ClaudeCliDetection } from "../lib/providerSignIn";
import type { ProviderAccountView, TaskModelRoute } from "../lib/types";
import { ClaudeCliStatus, ModelsPanel, XaiSignInStatus } from "./ModelsPanel";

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

describe("SuperGrok model discovery", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    localStorage.clear();
  });

  it("loads OAuth models on approval and refreshes on picker open without changing saved choices", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const el = document.createElement("div");
    const root = createRoot(el);
    const click = async (text: string) => {
      const button = [...el.querySelectorAll("button")].find((b) => b.textContent?.includes(text));
      if (!button) throw new Error(`Missing button: ${text}`);
      await act(async () => button.click());
    };
    const picker = (label: string) => {
      const select = el.querySelector<HTMLSelectElement>(`select[aria-label^="${label}"]`);
      if (!select) throw new Error(`Missing picker: ${label}`);
      return select;
    };
    function Panel() {
      const [providers, setProviders] = useState<ProviderAccountView[]>([]);
      const [routes, setRoutes] = useState<TaskModelRoute[]>([]);
      const load = async () => {
        setProviders(await api.llmListProviders());
        setRoutes(await api.llmListTaskRoutes());
      };
      return <ModelsPanel providers={providers} routes={routes} offline={false} onChanged={load} />;
    }
    const refresh = vi.spyOn(api, "llmRefreshProviderModels");
    await act(async () => root.render(<Panel />));
    await click("SuperGrok");
    await click("Start sign-in");
    expect(refresh).not.toHaveBeenCalled();
    await click("I approved it");
    expect(refresh.mock.calls).toEqual([["xai_oauth"]]);
    expect(el.textContent).toContain("Fetch live models");
    expect(el.textContent).toContain("grok-live");
    const saved = await api.llmListTaskRoutes();
    const selected = picker("Default model").value;
    await api.llmAddCustomModel("xai_oauth", "grok-new");
    await act(async () => {
      picker("Default model").dispatchEvent(new MouseEvent("pointerdown", { bubbles: true }));
    });
    expect(refresh.mock.calls).toEqual([["xai_oauth"], ["xai_oauth"]]);
    expect(picker("Default model").textContent).toContain("grok-new");
    expect(picker("Default model").value).toBe(selected);
    refresh.mockRejectedValueOnce(new Error("Offline"));
    await act(async () => {
      picker("Default model").dispatchEvent(new KeyboardEvent("keydown", { key: " ", bubbles: true }));
    });
    expect(refresh.mock.calls).toEqual([["xai_oauth"], ["xai_oauth"], ["xai_oauth"]]);
    expect(picker("Default model").textContent).toContain("grok-live");
    expect(picker("Default model").textContent).toContain("grok-new");
    expect(await api.llmListTaskRoutes()).toEqual(saved);
    await act(async () => root.unmount());
  });
});
