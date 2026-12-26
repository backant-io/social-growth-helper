import { beforeEach, describe, expect, it, vi } from "vitest";
import { clearScreen, find, press, settle, show, type } from "../test/screen";
import { AnalyticsPage } from "./AnalyticsPage";
import { analyticsApi, evaluatePreviewSpec, resetPreviewStore } from "./api";

beforeEach(async () => {
  await clearScreen();
  resetPreviewStore();
  vi.restoreAllMocks();
  vi.spyOn(window, "prompt").mockImplementation(() => null);
  vi.spyOn(window, "confirm").mockImplementation(() => false);
});

const shown = () => document.body.textContent ?? "";
const layouts = async () => (await analyticsApi.getDashboard(30)).layouts.map((layout) => layout.name);
const cardOf = (title: string) => find("region", new RegExp(`^${title}`));

async function customize() {
  await show(<AnalyticsPage go={() => undefined} />);
  await press("button", "Customize");
  await press("button", "More");
}

describe("layouts in the window of the app, where prompt and confirm do nothing", () => {
  it("renames and duplicates with an own dialog", async () => {
    await customize();
    await press("button", "Rename layout");
    await type(find("textbox", "Name"), "  Week view ");
    await press("button", "Rename");
    expect(await layouts()).toEqual(["Week view"]);

    await press("button", "More");
    await press("button", "Duplicate layout");
    expect(find("textbox", "Name")).toMatchObject({ value: "Week view Copy" });
    await press("button", "Duplicate");
    expect(await layouts()).toEqual(["Week view", "Week view Copy"]);
    expect(window.prompt).not.toHaveBeenCalled();
  });

  it("deletes a layout only after a question", async () => {
    await customize();
    await press("button", /^Save new version/);
    await press("button", "More");
    await press("button", "Delete this layout");
    expect(await layouts()).toHaveLength(2);
    await press("button", "Cancel");
    expect(await layouts()).toHaveLength(2);
    await press("button", "More");
    await press("button", "Delete this layout");
    await press("button", "Delete", find("dialog", "Delete this layout?"));
    expect(await layouts()).toHaveLength(1);
  });
});

describe("the chart window", () => {
  it("is a dialog, and Cancel changes nothing", async () => {
    await customize();
    await press("button", "Add widget");
    const dialog = find("dialog", "Add a chart");
    expect(dialog.contains(document.activeElement)).toBe(true);
    await press("button", "Cancel", dialog);
    expect((await analyticsApi.getDashboard(30)).widgets).toHaveLength(12);
  });

  it("makes a new chart from each suggestion", async () => {
    await customize();
    await press("button", "Add widget");
    const titles: Array<string | null | undefined> = [];
    for (const suggestion of ["Weekly reply impressions stacked by AI model", "Scatter of my edits and impressions", "Heatmap of reply time and author size", "Funnel of impressions by post type", "Table of my best templates"]) {
      await press("button", suggestion);
      titles.push(find("region", "Preview").querySelector("h3")?.textContent);
    }
    expect(titles).toEqual(["Weekly reply impressions stacked by AI model", "Your Edits and Impressions", "Reply Time and Author Size", "Impressions by Post Type", "Posts by Template"]);
  });

  it("changes the days of one chart, and the page does not change them back", async () => {
    await show(<AnalyticsPage go={() => undefined} />);
    await press("button", "Change", cardOf("Claude vs Grok Performance"));
    await type(find("textbox", "What do you want to change?"), "last 7 days");
    await press("button", "Preview");
    expect(find("region", "Preview").textContent).toContain("Data of the last 7 days.");
    expect(find("region", "Preview").textContent).toContain("9,875");
    await press("button", "Save");
    const card = cardOf("Claude vs Grok Performance").textContent;
    expect(card).toContain("9,875");
    expect(card).toContain("Always the last 7 days");

    await press("button", "Change", cardOf("Claude vs Grok Performance"));
    await type(find("textbox", "What do you want to change?"), "same days as the page");
    await press("button", "Preview");
    await press("button", "Save");
    expect(cardOf("Claude vs Grok Performance").textContent).not.toContain("Always the last");
  });

  it("does not offer an account total for days that X does not give", async () => {
    await show(<AnalyticsPage go={() => undefined} />);
    await press("button", "Change", cardOf("ImpressionsChange"));
    await type(find("textbox", "What do you want to change?"), "last 14 days");
    await press("button", "Preview");
    expect(find("dialog", "Change: Impressions").textContent).toContain("X gives account totals only for 7 days or 4 weeks");
    await type(find("textbox", "What do you want to change?"), "last 7 days");
    await press("button", "Preview");
    expect(find("region", "Preview").textContent).toMatch(/^Impressions31\.5K7 days to Nov 27/);
  });
});

describe("export of the numbers of a chart", () => {
  it("says where the file is, and says nothing after Cancel", async () => {
    const save = vi.spyOn(analyticsApi, "exportWidgetCsv").mockResolvedValue(null);
    await show(<AnalyticsPage go={() => undefined} />);
    await press("button", "CSV", cardOf("Claude vs Grok Performance"));
    expect(shown()).not.toContain("Saved as");
    save.mockResolvedValue("/Users/demo/Desktop/numbers.csv");
    await press("button", "CSV", cardOf("Claude vs Grok Performance"));
    expect(save).toHaveBeenLastCalledWith(expect.objectContaining({ title: "Claude vs Grok Performance" }), 30, "Claude-vs-Grok-Performance-30d.csv");
    expect(shown()).toContain("Saved as /Users/demo/Desktop/numbers.csv");
  });
});

describe("the days of the numbers", () => {
  it("are on each total and on the activity", async () => {
    await show(<AnalyticsPage go={() => undefined} />);
    expect(cardOf("ImpressionsChange").textContent).toMatch(/142\.3K28 days to Nov 27/);
    expect(shown()).toMatch(/Your activity in 30 days\+Scouted posts24/);
    expect(shown()).not.toMatch(/Updated|just now/);
    await press("button", "7 days");
    await settle();
    expect(cardOf("ImpressionsChange").textContent).toMatch(/31\.5K7 days to Nov 27/);
    expect(shown()).toMatch(/Your activity in 7 days\+Scouted posts9/);
  });

  it("decide which posts are the best", () => {
    const best = (days: number) =>
      evaluatePreviewSpec({ title: "Best", view: "v_analytics_winners_flops", chart_type: "table", group_by: [], metrics: [], select_columns: ["platform_post_id"], filters: [{ column: "tier", op: "eq", value: "winner" }], sort: null, limit: 5, window_days: null, options: {} }, days).rows;
    expect(best(30)).toEqual([{ platform_post_id: "1003" }]);
    expect(best(7)).toEqual([{ platform_post_id: "1004" }]);
  });
});
