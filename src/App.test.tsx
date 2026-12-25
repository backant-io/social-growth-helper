import { beforeEach, describe, expect, it } from "vitest";
import App from "./App";
import { SECTIONS } from "./components/sections";
import { api } from "./lib/api";
import { resetCompose } from "./pages/write/compose";
import { clearScreen, find, key, press, settle, show, type } from "./test/screen";

const title = () => document.querySelector("main h1")?.textContent;

beforeEach(async () => {
  await clearScreen();
  resetCompose();
  await api.acknowledgeRules(1, true);
  await api.completeTour();
});

describe("the app", () => {
  it("starts on Today and opens each page from the sidebar", async () => {
    await show(<App />);
    expect(title()).toBe("Today");
    const names = [...document.querySelectorAll('nav[aria-label="Main"] button span.flex-1')].map((name) => name.textContent);
    expect(names).toEqual(["Today", "Scout", "Write", "Inbox", "Discover", "Analytics", "Voice", "Settings"]);
    for (const { id, label } of SECTIONS) {
      document.querySelector<HTMLElement>(`[data-tour="nav-${id}"]`)?.click();
      await settle();
      expect(title()).toBe(label);
    }
  });

  it("opens each page with the keyboard, also from a text field", async () => {
    await show(<App />);
    for (const [index, { label }] of SECTIONS.entries()) {
      await key(document.activeElement ?? document.body, { key: String(index + 1), metaKey: true });
      expect(title()).toBe(label);
    }
  });

  it("finds an action by its name", async () => {
    await show(<App />);
    await key(document.body, { key: "k", ctrlKey: true });
    const field = find("textbox", "Page or action");
    await type(field, "what worked");
    await key(field, { key: "Enter" });
    expect(title()).toBe("Analytics");
    expect(find("tab", "What worked").getAttribute("aria-selected")).toBe("true");
  });

  it("starts Scout from Today with the start dialog open", async () => {
    await show(<App />);
    await key(document.body, { key: "k", ctrlKey: true });
    await type(find("textbox", "Page or action"), "start a scout");
    await key(find("textbox", "Page or action"), { key: "Enter" });
    find("dialog", "Start scouting");
  });

  it("keeps the pages closed and out of the keyboard order until the rules are confirmed", async () => {
    localStorage.clear();
    await show(<App />);
    expect(document.querySelector('nav[aria-label="Main"]')?.textContent).toContain("Todaylocked");
    expect(document.querySelector("[inert]")?.contains(document.querySelector("main"))).toBe(true);
    await press("button", "Skip setup and explore");
    expect(title()).toBe("Today");
    find("button", "Finish setup");
  });
});
