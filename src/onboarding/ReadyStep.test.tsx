import { beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../lib/api";
import type { BrowserInfo, TaskModelRoute } from "../lib/types";
import { p3 } from "../phase3/api";
import { clearScreen, press, show } from "../test/screen";
import { ReadyStep } from "./ReadyStep";

const browser = (over: Partial<BrowserInfo>): BrowserInfo => ({ install: { path: "/chrome", kind: "chrome", from_override: false }, problem: null, override_path: null, running: true, version_check: null, display_server: "macos", placement_hint: null, x_logged_in: true, profile_dir: "", ...over });
const route = (model_id: string | null): TaskModelRoute => ({ task_type: "reply_drafting", provider_account_id: model_id && "a", model_id, reasoning_effort: null, temperature: null, fallback_account_id: null, fallback_model_id: null, max_calls_per_hour: null, updated_at: "" });

function prepare({ isSignedIn, model }: { isSignedIn: boolean; model: string | null }) {
  vi.spyOn(api, "browserInfo").mockResolvedValue(browser({ x_logged_in: isSignedIn }));
  vi.spyOn(api, "llmListTaskRoutes").mockResolvedValue([route(model)]);
  vi.spyOn(api, "getPreferences").mockResolvedValue({ niche_topics: ["rust"], prefer_accounts: [], avoid_accounts: [], languages: ["en"] });
}

beforeEach(async () => {
  await clearScreen();
  vi.restoreAllMocks();
});

describe("the end of the setup", () => {
  it("starts the first Scout session with the topics of the user and opens Scout", async () => {
    prepare({ isSignedIn: true, model: "sonnet" });
    const start = vi.spyOn(p3, "scoutStart").mockResolvedValue("s1");
    const finish = vi.fn(async () => undefined);
    await show(<ReadyStep onBack={() => undefined} onFinish={finish} />);
    await press("button", "Start the first Scout session");
    expect(start.mock.calls[0][0]).toMatchObject({ feed_source: "keywords", keywords: ["rust"] });
    expect(finish).toHaveBeenCalledWith({ section: "scout", setup: false });
  });

  it("stays open and says why when the session does not start", async () => {
    prepare({ isSignedIn: true, model: "sonnet" });
    vi.spyOn(p3, "scoutStart").mockRejectedValue(new Error("The X window did not open."));
    const finish = vi.fn(async () => undefined);
    await show(<ReadyStep onBack={() => undefined} onFinish={finish} />);
    await press("button", "Start the first Scout session");
    expect(document.body.textContent).toContain("The X window did not open.");
    expect(finish).not.toHaveBeenCalled();
  });

  it("opens the X window with no error, and says what to do in it", async () => {
    prepare({ isSignedIn: false, model: null });
    vi.spyOn(api, "launchX").mockImplementation(async () => {
      vi.spyOn(api, "browserInfo").mockResolvedValue(browser({ x_logged_in: false, running: true }));
    });
    vi.spyOn(api, "browserInfo").mockResolvedValue(browser({ x_logged_in: false, running: false }));
    await show(<ReadyStep onBack={() => undefined} onFinish={async () => undefined} />);
    expect(document.body.textContent).toContain("One time, in the X window of this app.");
    await press("button", "Open the X window");
    expect(document.body.textContent).toContain("The X window is open. Sign in there.");
    expect(document.querySelector("[role=alert]")).toBeNull();
  });

  it("has Try again, Back and Go to Today when the state cannot be read", async () => {
    prepare({ isSignedIn: true, model: "sonnet" });
    vi.spyOn(api, "llmListTaskRoutes").mockRejectedValue(new Error("storage error: database is locked"));
    const back = vi.fn();
    const finish = vi.fn(async () => undefined);
    await show(<ReadyStep onBack={back} onFinish={finish} />);
    expect(document.body.textContent).toContain("The app could not read the state of your setup.");
    expect(document.body.textContent).not.toContain("database");
    await press("button", "Back");
    expect(back).toHaveBeenCalledTimes(1);
    await press("button", "Go to Today");
    expect(finish).toHaveBeenCalledWith({ section: "today" });
    vi.spyOn(api, "llmListTaskRoutes").mockResolvedValue([route("sonnet")]);
    await press("button", "Try again");
    expect(document.body.textContent).toContain("Ready for your first session");
  });

  it("names what is missing and does not offer a session that cannot work", async () => {
    prepare({ isSignedIn: false, model: null });
    const finish = vi.fn(async () => undefined);
    await show(<ReadyStep onBack={() => undefined} onFinish={finish} />);
    for (const part of ["Almost ready", "Sign in to X", "Connect an AI"]) expect(document.body.textContent).toContain(part);
    expect(document.body.textContent).not.toContain("Start the first Scout session");
    await press("button", "Go to Today");
    expect(finish).toHaveBeenCalledWith({ section: "today" });
  });
});
