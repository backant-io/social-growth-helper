import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { coveredNote, formatField, startOf, valueLabel } from "../labels";
import type { ChartType, WidgetMetric, WidgetQueryResult, WidgetSpec } from "../types";
import { chartNote, WidgetChartRenderer } from "./ChartPrimitives";

const metric = (column: string, agg: WidgetMetric["agg"], alias: string): WidgetMetric => ({ column, agg, alias });

function chart(chart_type: ChartType, metrics: WidgetMetric[], options: WidgetSpec["options"] = {}): WidgetSpec {
  return { title: "T", view: "v_analytics_by_model", chart_type, group_by: [], metrics, select_columns: [], filters: [], sort: null, limit: 10, window_days: null, options };
}

function result(rows: Array<Record<string, unknown>>, more: Partial<WidgetQueryResult> = {}): WidgetQueryResult {
  return { columns: Object.keys(rows[0] ?? {}), rows, row_count: rows.length, total_rows: rows.length, window_days: 30, covers: null, executed_view: "", ...more };
}

function draw(spec: WidgetSpec, rows: Array<Record<string, unknown>>, covers: WidgetQueryResult["covers"] = null): Document {
  const data = result(rows, { covers });
  return new DOMParser().parseFromString(renderToStaticMarkup(createElement(WidgetChartRenderer, { spec, data })), "text/html");
}

const text = (page: Document) => page.body.textContent ?? "";
const averages = [metric("impressions", "avg", "avg_impressions"), metric("engagement_rate", "avg", "avg_engagement"), metric("edit_distance", "avg", "avg_edit_distance"), metric("platform_post_id", "count", "posts")];

describe("a value that the app does not know", () => {
  it("is a dash in a tile, without the days that it does not cover", () => {
    const tile = chart("kpi", [metric("impressions", "avg", "n")], { value_field: "n" });
    const covers = { since: "2026-11-20T10:00:00Z", until: "2026-11-27T10:00:00Z" };
    expect(text(draw(tile, [{ n: null }], covers))).toBe("—");
    expect(text(draw(tile, [{ n: 0 }], covers))).toMatch(/^07 days to /);
  });

  it("is a dash in a bar and is not in the line below it", () => {
    const page = draw(chart("bar", averages, { x_field: "model_family", y_field: "avg_impressions" }), [
      { model_family: "Claude", avg_impressions: 6116.67, avg_engagement: 3.561, avg_edit_distance: 4.5, posts: 4 },
      { model_family: "External", avg_impressions: null, avg_engagement: null, avg_edit_distance: null, posts: 1 },
    ]);
    const [claude, outside] = [...page.querySelectorAll("li")].map((row) => row.textContent);
    expect(claude).toBe("Claude6,1173.56% engagement rate · 4.5 characters changed by you · 4 posts");
    expect(outside).toBe("Posted outside the app—1 post");
  });

  it("is not a point at the bottom of a scatter or a line", () => {
    const scatter = chart("scatter", [], { x_field: "edit_distance", y_field: "impressions" });
    expect(draw(scatter, [{ edit_distance: 3, impressions: 90 }, { edit_distance: null, impressions: 900 }, { edit_distance: 5, impressions: null }]).querySelectorAll("circle")).toHaveLength(1);
    expect(text(draw(scatter, [{ edit_distance: null, impressions: 90 }]))).toContain("No data");
    const line = chart("line", [metric("impressions", "sum", "impressions")], { x_field: "day", y_field: "impressions" });
    expect(text(draw(line, [{ day: "2026-11-05", impressions: null }]))).toContain("No data");
  });

  it("is a dash in a heatmap, a stack and a table", () => {
    const heat = chart("heatmap", averages.slice(0, 1), { x_field: "timing_bucket", y_field: "follower_tier", value_field: "avg_impressions" });
    const cells = draw(heat, [{ timing_bucket: "<15m", follower_tier: "<1k", avg_impressions: null, posts: 2 }]);
    expect(cells.querySelector("tbody td:last-child")?.textContent).toBe("—");
    expect(text(cells)).toContain("Age of the post");
    const stack = chart("stacked_bar", averages.slice(0, 1), { x_field: "week", series_field: "model_family", y_field: "avg_impressions" });
    expect(text(draw(stack, [{ week: "2026-W47", model_family: "Claude", avg_impressions: null }]))).toBe("Week of Nov 23—");
    expect([...draw(chart("table", averages), [{ avg_impressions: null, avg_engagement: 3.5, posts: 2 }]).querySelectorAll("td")].map((cell) => cell.textContent)).toEqual(["—", "3.50%", "2"]);
  });
});

describe("the line of a trend", () => {
  const rows = [
    { day: "2026-11-05", model_family: "Claude", impressions: 100 },
    { day: "2026-11-10", model_family: "Grok", impressions: 50 },
    { day: "2026-11-15", model_family: "Claude", impressions: 200 },
    { day: "2026-11-25", model_family: "Claude", impressions: 80 },
    { day: "2026-11-26", model_family: "Claude", impressions: 90 },
  ];
  const page = draw(chart("line", [metric("impressions", "sum", "impressions")], { x_field: "day", y_field: "impressions", series_field: "model_family" }), rows);
  const placesOf = (series: string) => [...page.querySelectorAll(`[data-series=${series}] circle[r="2.5"]`)].map((circle) => Number(circle.getAttribute("cx")));

  it("gives each day the same space", () => {
    const [nov5, nov15, nov25, nov26] = placesOf("Claude");
    expect((nov15 - nov5) / 10).toBeCloseTo((nov25 - nov15) / 10);
    expect((nov15 - nov5) / 10).toBeCloseTo(nov26 - nov25);
    expect((placesOf("Grok")[0] - nov5) / 5).toBeCloseTo(nov26 - nov25);
  });

  it("does not fall to 0 on a day without a post of the model", () => {
    expect(placesOf("Claude")).toHaveLength(4);
    expect(placesOf("Grok")).toHaveLength(1);
  });

  it("has text of 12 px in real pixels", () => {
    const svg = page.querySelector("svg");
    expect(svg?.getAttribute("viewBox")).toBeNull();
    for (const label of page.querySelectorAll("svg text")) expect(label.getAttribute("class")).toContain("text-xs");
    expect(text(page)).toContain("Nov 5");
  });
});

it("gives each kind of number one format", () => {
  const spec = chart("bar", averages);
  expect(["avg_impressions", "avg_engagement", "posts"].map((field) => formatField(spec, field, 8.004))).toEqual(["8", "8.00%", "8"]);
  expect([999.6, 6966.67, 9999.7, 13_100, 999_960, 2_400_000].map((n) => formatField(spec, "impressions", n))).toEqual(["1,000", "6,967", "10.0K", "13.1K", "1.0M", "2.4M"]);
  expect([formatField(spec, "follower_delta", 12), formatField(spec, "follower_delta", -3), formatField(spec, "likes", 0.4), formatField(spec, "personal_win_rate", 0.42)]).toEqual(["+12", "-3", "0.4", "42%"]);
});

it("says what the numbers of a chart are, also when the chart has no text of its own", () => {
  const data = result([{ model_family: "Claude", avg_impressions: 5 }]);
  expect(chartNote(chart("bar", averages, { y_field: "avg_impressions" }), data)).toBe("Average impressions");
  expect(chartNote({ ...chart("bar", averages, { subtitle: "Results of replies" }), window_days: 7 }, data)).toBe("Results of replies · Always the last 7 days");
  expect([...draw(chart("table", averages), [{ avg_impressions: 5, posts: 1 }]).querySelectorAll("th")].map((head) => head.textContent)).toEqual(["Average impressions", "Posts"]);
});

it("says that a chart does not show all rows", () => {
  const gallery = chart("table", [], { subtitle: "Best and weakest", gallery_mode: true });
  expect(chartNote(gallery, result([{ tier: "winner" }, { tier: "flop" }], { total_rows: 42 }))).toBe("Best and weakest · Shows 2 of 42");
  const trend: WidgetSpec = { ...chart("line", averages, { subtitle: "Each day" }), group_by: ["day"], window_days: 90 };
  expect(chartNote(trend, result([{ day: "2026-11-05" }], { total_rows: 90 }))).toBe("Each day · Always the last 90 days · Older days are not shown");
});

it("says the days that X gave for an account total, not the days of the request", () => {
  const total: WidgetSpec = { ...chart("bar", [metric("impressions", "latest", "impressions")]), view: "v_analytics_account_overview", window_days: 30 };
  const covers = { since: "2025-10-30T10:00:00Z", until: "2025-11-27T10:00:00Z" };
  expect(chartNote(total, result([{ impressions: 5 }], { covers }))).toBe("Impressions · 28 days to Nov 27, 2025");
});

it("has one name for posts from outside the app", () => {
  expect(valueLabel("model_family", "External")).toBe(valueLabel("draft_kind", "external"));
  expect(valueLabel("actions_bundle", "thread_part")).toBe("Later part of a thread");
});

it("knows the first day of a stored week", () => {
  const day = (label: string) => new Date(startOf(label) ?? Number.NaN).toISOString().slice(0, 10);
  expect([day("2026-W00"), day("2026-W01"), day("2026-W47"), day("2024-W01"), day("2023-W01")]).toEqual(["2026-01-01", "2026-01-05", "2026-11-23", "2024-01-01", "2023-01-02"]);
  expect(startOf("Claude")).toBeNull();
});

it("says which days a total covers", () => {
  const now = Date.parse("2026-11-27T12:00:00Z");
  expect(coveredNote({ since: "2026-10-30T10:00:00Z", until: "2026-11-27T10:00:00Z" }, now)).toBe("28 days to today");
  expect(coveredNote({ since: "2026-10-11T10:00:00Z", until: "2026-10-18T10:00:00Z" }, now)).toBe("7 days to Oct 18");
  expect(coveredNote({ since: null, until: "2026-11-20T10:00:00Z" }, now)).toBe("on Nov 20");
  expect(coveredNote(null, now)).toBeNull();
});
