import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { ScoutVisibleToggle } from "../pages/settings/BrowserPanel";
import {
  SCOUT_VISIBLE_ON,
  SCOUT_VISIBLE_SETTING,
  scoutRunsInBackground,
  scoutVisibleFromSetting,
  scoutVisibleToSetting,
} from "./scoutVisible";

describe("scout_visible_browser binding", () => {
  it("defaults to background Scout when the setting is missing or off", () => {
    expect(SCOUT_VISIBLE_SETTING).toBe("scout_visible_browser");
    expect(scoutVisibleFromSetting(undefined)).toBe(false);
    expect(scoutVisibleFromSetting(null)).toBe(false);
    expect(scoutVisibleFromSetting("0")).toBe(false);
    expect(scoutVisibleFromSetting("")).toBe(false);
    expect(scoutVisibleFromSetting("yes")).toBe(false);
    expect(scoutRunsInBackground(false)).toBe(true);
    expect(scoutVisibleToSetting(false)).toBe("0");
  });

  it("turns on only for the explicit visible-window value", () => {
    expect(scoutVisibleFromSetting(SCOUT_VISIBLE_ON)).toBe(true);
    expect(scoutRunsInBackground(true)).toBe(false);
    expect(scoutVisibleToSetting(true)).toBe("1");
  });
});

describe("ScoutVisibleToggle", () => {
  it("renders unchecked by default so background Scout stays the default", () => {
    const html = renderToStaticMarkup(<ScoutVisibleToggle checked={false} onChange={() => undefined} />);
    expect(html).toContain("Scout in the visible window");
    expect(html).toContain('aria-label="Scout in the visible window"');
    expect(html).toContain("background");
    expect(html).toContain("(default)");
    // React SSR omits `checked` when false
    expect(html).not.toContain(" checked");
  });

  it("binds the checkbox checked state when visible Scout is chosen", () => {
    const html = renderToStaticMarkup(<ScoutVisibleToggle checked onChange={() => undefined} />);
    expect(html).toContain(" checked");
    expect(html).toContain("Scout in the visible window");
    expect(html).toContain("managed X window");
  });
});
