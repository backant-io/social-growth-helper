import { act } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import { api } from "./lib/api";
import { p3 } from "./phase3/api";
import { clearElementsOnly, clearScreen, find, key, press, settle, show, type } from "./test/screen";

const { menu } = vi.hoisted(() => {
  const menu: { select: (action: string) => void } = { select: () => undefined };
  return { menu };
});
vi.mock("./lib/api", async (load) => ({
  ...(await load<typeof import("./lib/api")>()),
  listen: async (name: string, handler: (action: string) => void) => {
    if (name === "menu-action") menu.select = handler;
    return () => undefined;
  },
}));

const text = () => document.body.textContent ?? "";
const pageTitle = () => document.querySelector("main h1")?.textContent;
const setup = () => document.querySelector<HTMLElement>('[role="dialog"]');
const focused = () => document.activeElement?.getAttribute("aria-label") ?? document.activeElement?.textContent;

async function restart() {
  await clearElementsOnly();
  await show(<App />);
}

async function takeTour() {
  await press("button", "Take the 1 minute tour");
  while (!text().includes("Continue to setup")) await press("button", "Next");
  await press("button", "Continue to setup");
}

async function confirmRules() {
  await act(async () => setup()?.querySelector<HTMLInputElement>('[type="checkbox"]')?.click());
  await press("button", "Confirm and continue");
}

async function goToSignIn() {
  await takeTour();
  await confirmRules();
  await type(find("textbox", "Niche topics"), "rust");
  await press("button", "Save and continue");
  expect(text()).toContain("Setup, step 3 of 6");
}

async function selectInMenu(action: string) {
  await act(async () => menu.select(action));
  await settle();
}

beforeEach(async () => {
  await clearScreen();
  vi.restoreAllMocks();
  await show(<App />);
});

describe("Skip setup", () => {
  it("opens Today with one click after the rules are confirmed", async () => {
    await goToSignIn();
    await press("button", "Skip setup");
    expect(setup()).toBeNull();
    expect(pageTitle()).toBe("Today");
    await restart();
    expect(setup()).toBeNull();
  });

  it("shows on each page that the setup is open, with a button that opens it", async () => {
    await press("button", "Skip setup and explore");
    await key(document.body, { key: "2", metaKey: true });
    expect(text()).toContain("The setup is not finished.");
    await press("button", "Finish setup");
    expect(text()).toContain("Setup, step 1 of 6");
  });

  it("gives a refused Scout start a button that opens the setup", async () => {
    vi.spyOn(p3, "scoutStart").mockRejectedValue(new Error("Finish the setup first."));
    await press("button", "Skip setup and explore");
    await key(document.body, { key: "2", metaKey: true });
    await press("button", "Start scouting");
    await press("button", "Start");
    const dialog = find("dialog", "Start scouting");
    expect(dialog.textContent).toContain("Finish the setup first.");
    await press("button", "Finish setup", dialog);
    expect(document.querySelector("dialog")).toBeNull();
    expect(text()).toContain("Setup, step 1 of 6");
  });
});

describe("a restart", () => {
  it("asks for the setup after the state could be read", async () => {
    const read = vi.spyOn(api, "onboardingStatus").mockRejectedValue(new Error("storage error: database is locked"));
    await restart();
    expect(text()).toContain("The app could not read the state of the setup.");
    read.mockRestore();
    await press("button", "Try again");
    find("button", "Take the 1 minute tour");
  });

  it("continues the setup at the step where the user stopped", async () => {
    await goToSignIn();
    await restart();
    expect(text()).toContain("Setup, step 3 of 6");
    expect(setup()?.querySelector("h2")?.textContent).toBe("Sign in to X");
  });

  it("continues the setup on the rules after Finish setup, and does not show the rules alone", async () => {
    await press("button", "Skip setup and explore");
    await press("button", "Finish setup");
    await restart();
    expect(text()).toContain("Setup, step 1 of 6");
    await press("button", "Skip setup");
    expect(setup()).toBeNull();
    expect(pageTitle()).toBe("Today");
  });

  it("asks for changed rules one time, and Close closes them", async () => {
    await api.completeTour();
    await restart();
    find("button", "Confirm and continue");
    await press("button", "Close");
    expect(setup()).toBeNull();
    await restart();
    expect(setup()).toBeNull();
    find("button", "Finish setup");
  });
});

describe("the tour after Skip", () => {
  it("closes at its end and does not ask for the rules", async () => {
    await press("button", "Skip setup and explore");
    await key(document.body, { key: "8", metaKey: true });
    await press("button", "Replay tour");
    while (!text().includes("Done")) await press("button", "Next");
    await press("button", "Done");
    expect(setup()).toBeNull();
    expect(pageTitle()).toBe("Settings");
    await restart();
    expect(setup()).toBeNull();
  });
});

describe("the Help menu in the setup", () => {
  it("opens the rules, and Close goes back to the step", async () => {
    await goToSignIn();
    await selectInMenu("read_rules");
    find("button", "Close");
    expect(setup()?.querySelector("h2")?.textContent).toBe("Rules of engagement");
    await press("button", "Close");
    expect(setup()?.querySelector("h2")?.textContent).toBe("Sign in to X");
  });

  it("opens the tour, and Close goes back to the step", async () => {
    await goToSignIn();
    await selectInMenu("replay_tour");
    expect(text()).toContain("1 of 8");
    await press("button", "Close");
    expect(setup()?.querySelector("h2")?.textContent).toBe("Sign in to X");
  });

  it("goes back to the welcome page when the setup did not start", async () => {
    await selectInMenu("read_rules");
    await press("button", "Close");
    find("button", "Take the 1 minute tour");
  });
});

describe("the keyboard focus", () => {
  it("is in each step of the setup, and Enter in the topics continues", async () => {
    await takeTour();
    expect(focused()).toBe("Rules");
    await confirmRules();
    expect(focused()).toBe("Niche topics");
    await act(async () => document.activeElement?.closest("form")?.requestSubmit());
    await settle();
    expect(focused()).toBe("Sign in to X");
    for (const title of ["Connect an AI", "How do you write?", "Almost ready"]) {
      await press("button", "Skip for now");
      expect(focused()).toBe(title);
    }
  });

  it("moves into the page that a shortcut opens, but a field that wants it keeps it", async () => {
    await press("button", "Skip setup and explore");
    const main = document.querySelector("main");
    for (const page of ["5", "8", "1"]) {
      document.querySelector<HTMLElement>("nav button")?.focus();
      await key(document.body, { key: page, metaKey: true });
      expect(main?.contains(document.activeElement)).toBe(true);
    }
    await key(document.body, { key: "3", metaKey: true });
    expect(focused()).toBe("Post text");
  });
});
