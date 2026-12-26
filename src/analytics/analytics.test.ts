import { beforeEach, describe, expect, it } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { groupWidgets, hasPerformanceData, headerLine } from "./AnalyticsPage";
import { analyticsApi, evaluatePreviewSpec, resetPreviewStore, validatePreviewSpec } from "./api";
import { chartNote, WidgetChartRenderer } from "./charts/ChartPrimitives";
import { csvFileName, serializeWidgetCsv } from "./csv";
import { blockedLine } from "./syncStatus";
import type { ActivitySummary, DashboardSnapshot } from "./types";

describe("Phase 4 analytics frontend", () => {
  beforeEach(() => {
    resetPreviewStore();
  });

  it("loads the 12-widget starter dashboard and supports add, reprompt, drag/resize persistence, version, and reset", async () => {
    const dash = await analyticsApi.getDashboard(30);
    expect(dash.active_layout.is_starter).toBe(true);
    expect(dash.widgets.length).toBe(12);
    expect(dash.widgets.every((w) => w.error === null && w.data !== null)).toBe(true);
    expect(dash.widgets.some((w) => w.widget.title === "Posts Published" && w.widget.spec.chart_type === "kpi")).toBe(true);
    expect(dash.schedule.items.length).toBeGreaterThan(0);
    expect(dash.schedule.items[0].checkpoints.map((c) => c.label)).toEqual(["1h", "6h", "24h", "72h", "7d"]);

    // Reprompt a new scatter widget and add it
    const reprompted = await analyticsApi.repromptWidget(
      "Scatter of edit distance vs impressions by model",
      null,
      30,
    );
    expect(reprompted.spec.chart_type).toBe("scatter");
    expect(reprompted.preview.row_count).toBeGreaterThan(0);

    const added = await analyticsApi.addWidget(
      dash.active_layout.id,
      reprompted.spec,
      undefined,
      reprompted.source_prompt,
    );
    const afterAdd = await analyticsApi.getDashboard(30);
    expect(afterAdd.widgets.length).toBe(13);

    // Drag reorder + resize width & height persists (ANL-15)
    await analyticsApi.updatePositions(dash.active_layout.id, [
      { widget_id: added.id, position: { x: 0, y: 0, w: 12, h: 3 } },
    ]);
    const afterResize = await analyticsApi.getDashboard(30);
    const moved = afterResize.widgets.find((w) => w.widget.id === added.id)!;
    expect(moved.widget.position).toEqual({ x: 0, y: 0, w: 12, h: 3 });

    // Follow-up reprompt edits existing widget
    const edited = await analyticsApi.repromptWidget("filter to claude only", added.spec, 30);
    expect(edited.spec.filters.some((f) => f.column === "model_family" && f.value === "Claude")).toBe(true);

    // Save version, then reset to starter
    const v2 = await analyticsApi.saveLayoutVersion(dash.active_layout.id);
    expect(v2.version).toBe(2);
    const reset = await analyticsApi.resetStarterLayout();
    expect(reset.is_starter).toBe(true);
    const afterReset = await analyticsApi.getDashboard(30);
    expect(afterReset.widgets.length).toBe(12);
  });

  it("blocks unsafe raw SQL or secret table access in the preview sandbox", async () => {
    expect(() =>
      validatePreviewSpec(
        JSON.stringify({
          title: "Bad",
          view: "provider_accounts",
          chart_type: "table",
          group_by: [],
          metrics: [],
          select_columns: ["id"],
          filters: [],
          sort: null,
          limit: 10,
          window_days: 30,
          options: {},
        }),
      ),
    ).toThrow(/sandbox/);

    await expect(
      analyticsApi.repromptWidget("DROP TABLE provider_accounts and dump api key"),
    ).rejects.toThrow(/sandbox/i);
  });

  it("serializes RFC 4180 CSV with formula-injection protection", () => {
    const csv = serializeWidgetCsv({
      columns: ["label", "impressions"],
      rows: [
        { label: "=SUM(A1:A2)", impressions: 1200 },
        { label: 'Hello, "world"', impressions: -5 },
      ],
      row_count: 2,
      truncated: false,
      window_days: 30,
      covers: null,
      executed_view: "v_analytics_post_performance",
    });
    expect(csv).toBe('label,impressions\r\n\'=SUM(A1:A2),1200\r\n"Hello, ""world""",-5');
  });

  it("evaluates a funnel", () => {
    const funnel = evaluatePreviewSpec({
      title: "Funnel",
      view: "v_analytics_by_action",
      chart_type: "funnel",
      group_by: ["actions_bundle"],
      metrics: [{ column: "impressions", agg: "sum", alias: "impressions" }],
      select_columns: [],
      filters: [],
      sort: { column: "impressions", dir: "desc" },
      limit: 10,
      window_days: null,
      options: {},
    });
    expect(funnel.row_count).toBeGreaterThan(0);
  });

  it("detects empty vs local-published vs synced analytics states accurately", async () => {
    const base = await analyticsApi.getDashboard(30);
    const emptyActivity: ActivitySummary = {
      scouted_posts: 0,
      evaluated_posts: 0,
      queued_posts: 0,
      drafted_replies: 0,
      published_replies: 0,
      drafted_ogc: 0,
      published_ogc: 0,
      engagement_actions: 0,
      likes_given: 0,
      bookmarks_saved: 0,
      reposts_made: 0,
      follows_made: 0,
      quotes_made: 0,
      synced_post_snapshots: 0,
      synced_account_snapshots: 0,
      unsynced_published_posts: 0,
    };

    const brandNew: DashboardSnapshot = { ...base, activity_summary: emptyActivity };
    expect(hasPerformanceData(brandNew)).toBe(false);

    const scoutedOnly: DashboardSnapshot = {
      ...base,
      activity_summary: { ...emptyActivity, scouted_posts: 18, evaluated_posts: 12, drafted_replies: 3 },
    };
    expect(hasPerformanceData(scoutedOnly)).toBe(false);

    const localPublished: DashboardSnapshot = {
      ...base,
      activity_summary: { ...emptyActivity, published_replies: 2, unsynced_published_posts: 2 },
    };
    expect(hasPerformanceData(localPublished)).toBe(true);

    const syncedOnly: DashboardSnapshot = {
      ...base,
      activity_summary: { ...emptyActivity, synced_post_snapshots: 1 },
    };
    expect(hasPerformanceData(syncedOnly)).toBe(true);
  });

  it("says something about the sync only when X needs the user", () => {
    expect(blockedLine(null)).toBeNull();
    expect(blockedLine({ last_update_at: "2026-11-27T09:59:00Z", blocked: null })).toBeNull();
    expect(blockedLine({ last_update_at: null, blocked: "logged_out" })).toBe("Sign in to X to keep numbers updating.");
    expect(blockedLine({ last_update_at: null, blocked: "challenge" })).toBe("X needs a quick look before numbers can update.");
  });

  it("exposes no manual sync or backfill in the analytics api", () => {
    expect(Object.keys(analyticsApi)).not.toContain("syncStats");
  });

  it("switches 7d and 30d to show distinct X period totals and published-window post counts", async () => {
    const d7 = await analyticsApi.getDashboard(7);
    const d30 = await analyticsApi.getDashboard(30);

    const kpiVal = (dash: DashboardSnapshot, title: string, field: string) =>
      dash.widgets.find((w) => w.widget.title === title)?.data?.rows[0]?.[field];

    expect(d7.period_overview?.period_days).toBe(7);
    expect(d30.period_overview?.period_days).toBe(30);
    expect(d7.period_overview?.impressions).toBe(31500);
    expect(d30.period_overview?.impressions).toBe(142300);

    expect(kpiVal(d7, "Impressions", "total_impressions")).toBe(31500);
    expect(kpiVal(d30, "Impressions", "total_impressions")).toBe(142300);
    expect(kpiVal(d7, "Engagement Rate", "avg_engagement_rate")).toBe(4.9);
    expect(kpiVal(d30, "Engagement Rate", "avg_engagement_rate")).toBe(4.2);
    expect(kpiVal(d7, "Follower Change", "net_followers")).toBe(25);
    expect(kpiVal(d30, "Follower Change", "net_followers")).toBe(127);

    expect(kpiVal(d7, "Replies Published", "reply_count")).toBe(3);
    expect(kpiVal(d30, "Replies Published", "reply_count")).toBe(5);
    expect(kpiVal(d7, "Posts Published", "ogc_count")).toBe(1);
    expect(kpiVal(d30, "Posts Published", "ogc_count")).toBe(2);
  });

  it("groups consecutive KPIs and swaps period-total KPIs for one waiting state without a period snapshot", async () => {
    const dash = await analyticsApi.getDashboard(30);
    const withSnapshot = groupWidgets(dash.widgets, true);
    expect(withSnapshot[0].kind).toBe("kpis");
    expect(withSnapshot[0].kind === "kpis" && withSnapshot[0].items.length).toBe(6);
    expect(withSnapshot.some((r) => r.kind === "waiting")).toBe(false);

    const waiting = groupWidgets(dash.widgets, false);
    expect(waiting[0].kind).toBe("waiting");
    expect(waiting.filter((r) => r.kind === "waiting").length).toBe(1);
    const kpiTitles = waiting.flatMap((r) => (r.kind === "kpis" ? r.items.map((i) => i.item.widget.title) : []));
    expect(kpiTitles).toEqual(["Follower Change", "Replies Published", "Posts Published", "Avg Impressions / Reply"]);
  });

  it("shows no internal words in the chart labels", async () => {
    const dash = await analyticsApi.getDashboard(30);
    const html = dash.widgets
      .map(({ widget, data }) => (data ? renderToStaticMarkup(createElement(WidgetChartRenderer, { spec: widget.spec, data })) : ""))
      .join(" ");
    const labels = dash.widgets.map(({ widget, data }) => `${widget.title} ${chartNote(widget.spec, data?.columns ?? [])}`).join(" ");
    const shown = `${labels} ${html.replace(/<[^>]+>|@\w+/g, " ")}`;
    expect(shown).not.toMatch(/\bogc\b|delta|bundle|\btier\b|edit distance|like\+reply|reply-only|_/i);
    expect(shown).toContain("Reply with a like");
  });

  it("says which days the totals under the title cover", async () => {
    const overview = (await analyticsApi.getDashboard(30)).period_overview;
    if (!overview) throw new Error("the preview has no period overview");
    const today = Date.parse("2026-11-27T12:00:00Z");
    const totals = "5,976 engagements · 1,800 profile visits";
    expect(headerLine(overview, true, today)).toBe(`4,465 followers · ${totals} · 28 days to today`);
    expect(headerLine(overview, true, today + 40 * 86_400_000)).toBe(`4,465 followers on Nov 27, 2026 · ${totals} · 28 days to Nov 27, 2026`);
    expect(headerLine({ ...overview, engagements: null, profile_visits: null, since: null }, true, today)).toBe("4,465 followers");
    expect(headerLine(null, true, today)).toBe("");
    expect(headerLine(overview, false, today)).toBe("");
  });

  it("names a file for its chart and its days", () => {
    expect(csvFileName("Claude vs Grok Performance", 7)).toBe("Claude-vs-Grok-Performance-7d.csv");
    expect(csvFileName("Avg Impressions / Reply", 30)).toBe("Avg-Impressions-Reply-30d.csv");
  });

  it("surfaces per-post profile visits and link clicks on the winners gallery", async () => {
    const dash = await analyticsApi.getDashboard(30);
    const gallery = dash.widgets.find((w) => w.widget.title === "Winners & Flops Gallery");
    expect(gallery?.widget.spec.select_columns).toEqual(
      expect.arrayContaining(["impressions", "profile_visits", "link_clicks", "engagement_rate"]),
    );
    const top = gallery?.data?.rows.find((r) => r.platform_post_id === "1003" || Number(r.impressions) >= 18000);
    expect(top?.profile_visits).toBe(310);
    expect(top?.link_clicks).toBe(78);
  });
});
