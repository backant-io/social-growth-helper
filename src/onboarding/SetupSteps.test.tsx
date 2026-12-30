import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../lib/api";
import type { BrowserInfo } from "../lib/types";
import { VoicePage } from "../pages/voice/VoicePage";
import { clearElementsOnly, clearScreen, find, press, settle, show, type } from "../test/screen";
import { Onboarding } from "./Onboarding";
import { SetupStep } from "./SetupSteps";

const CHROME: BrowserInfo = { install: { path: "/chrome", kind: "chrome", from_override: false }, problem: null, override_path: null, running: false, version_check: null, display_server: "macos", placement_hint: null, x_logged_in: false, profile_dir: "" };
const text = () => document.body.textContent ?? "";
const next = vi.fn();
const showStep = (kind: "browser" | "providers" | "style") => show(<SetupStep kind={kind} rulesAcknowledged onBack={() => undefined} onNext={next} />);
const blackButtons = () => [...document.querySelectorAll("button")].filter((button) => /(^| )bg-zinc-950/.test(button.className)).map((button) => button.textContent);

let browser: BrowserInfo;

async function waitForNextRead() {
  await act(async () => vi.advanceTimersByTimeAsync(2000));
  await settle();
}

beforeEach(async () => {
  await clearScreen();
  vi.restoreAllMocks();
  vi.useFakeTimers();
  next.mockReset();
  browser = CHROME;
  vi.spyOn(api, "browserInfo").mockImplementation(async () => browser);
});

afterEach(() => vi.useRealTimers());

describe("Sign in to X", () => {
  it("opens the window with the main button and says what to do there, with no error", async () => {
    vi.spyOn(api, "launchX").mockImplementation(async () => {
      browser = { ...CHROME, running: true };
    });
    await showStep("browser");
    expect(blackButtons()).toEqual(["Open the X window"]);
    await press("button", "Open the X window");
    expect(text().split("Sign in there.")).toHaveLength(2);
    expect(document.querySelector("[role=alert]")).toBeNull();
  });

  it("says why when the login page does not open in a window that is open", async () => {
    browser = { ...CHROME, running: true };
    const launch = vi.spyOn(api, "launchX").mockRejectedValue(new Error("The login page of X did not open."));
    await showStep("browser");
    await press("button", "Open the X window");
    await waitForNextRead();
    expect(document.querySelector("[role=alert]")?.textContent).toBe("The login page of X did not open.");
    expect(text()).not.toContain("Sign in there.");
    launch.mockResolvedValue();
    await press("button", "Open the X window");
    expect(document.querySelector("[role=alert]")).toBeNull();
    expect(text()).toContain("Sign in there.");
  });

  it("follows the window: closed by the user, and signed in", async () => {
    browser = { ...CHROME, running: true };
    await showStep("browser");
    browser = CHROME;
    await waitForNextRead();
    expect(text()).toContain("Open the X window and sign in.");
    expect(find("button", "Open the X window").matches(":disabled")).toBe(false);
    browser = { ...CHROME, running: true, x_logged_in: true };
    await waitForNextRead();
    expect(text()).toContain("You are signed in to X.");
    expect(document.querySelector("[role=alert]")).toBeNull();
    expect(blackButtons()).toEqual(["Next"]);
  });

  it("cannot open a window without Chrome, and can after Chrome is installed", async () => {
    browser = { ...CHROME, install: null, problem: "Install Google Chrome." };
    await showStep("browser");
    expect(find("button", "Open the X window").matches(":disabled")).toBe(true);
    browser = CHROME;
    await waitForNextRead();
    expect(find("button", "Open the X window").matches(":disabled")).toBe(false);
    expect(text()).not.toContain("Install Google Chrome");
  });

  it("keeps a typed browser path while it reads the state again", async () => {
    await showStep("browser");
    await type(find("textbox", "Browser path override"), "/my/chrome");
    await waitForNextRead();
    expect((find("textbox", "Browser path override") as HTMLInputElement).value).toBe("/my/chrome");
  });
});

describe("Connect an AI", () => {
  it("has no black button that skips", async () => {
    await showStep("providers");
    expect(blackButtons()).toEqual([]);
    await press("button", "Skip for now");
    expect(next).toHaveBeenCalledTimes(1);
  });

  it("offers an own server in the same form as the other providers, and is complete with it", async () => {
    await showStep("providers");
    const server = [...document.querySelectorAll("li")].find((item) => item.textContent?.startsWith("Custom server"));
    expect(server?.textContent).toContain("Any OpenAI-compatible API: local models or your own gateway");
    await press("button", /^Custom server/, server);
    await type(find("textbox", "Server URL"), "http://127.0.0.1:18080/v1");
    expect(blackButtons()).toEqual(["Connect"]);
    await press("button", "Connect");
    expect(text()).toContain("Connected. A model is set for each task.");
    expect(blackButtons()).toEqual(["Next"]);
  });

  it("says so when the accounts cannot be read, and reads them again", async () => {
    const read = vi.spyOn(api, "llmListProviders").mockRejectedValueOnce(new Error("storage error: database is locked"));
    await showStep("providers");
    expect(text()).toContain("The app could not read your AI models.");
    read.mockRestore();
    await press("button", "Try again");
    expect(text()).toContain("Nothing is connected yet.");
  });

  it("says why Connect is off without internet", async () => {
    vi.spyOn(navigator, "onLine", "get").mockReturnValue(false);
    localStorage.setItem("sgh.setup_step", "providers");
    await show(<Onboarding mode="setup" rulesAcknowledged onFinished={() => undefined} onRulesAcknowledged={async () => undefined} onDismiss={() => undefined} onNavigate={() => undefined} />);
    expect(text()).toContain("Connect an AI");
    expect(text()).toContain("You are offline. You can connect X and an AI when the internet is back.");
  });
});

describe("How do you write?", () => {
  it("saves the text with the main button", async () => {
    await showStep("style");
    await type(find("textbox", "How you write"), "Short. One number.");
    expect(text()).not.toContain("Skip for now");
    await press("button", "Save and continue");
    expect(next).toHaveBeenCalledTimes(1);
    expect((await api.styleGetActiveGuide()).free_text_guide).toBe("Short. One number.");
  });

  it("stays on the step and says why when the text is not saved", async () => {
    vi.spyOn(api, "styleSaveGuideVersion").mockRejectedValue(new Error("The guide is too long."));
    await showStep("style");
    await type(find("textbox", "How you write"), "Short. One number.");
    await press("button", "Save and continue");
    expect(next).not.toHaveBeenCalled();
    expect(text()).toContain("The guide is too long.");
  });

  it("shows a text in Voice that the user typed but did not save", async () => {
    await showStep("style");
    await type(find("textbox", "How you write"), "Short. One number.");
    await clearElementsOnly();
    await show(<VoicePage tab="guide" go={() => undefined} suggestions={0} onSuggestions={() => undefined} />);
    expect((find("textbox", /^How you write/) as HTMLTextAreaElement).value).toBe("Short. One number.");
    expect(text()).toContain("Not saved yet.");
  });
});
