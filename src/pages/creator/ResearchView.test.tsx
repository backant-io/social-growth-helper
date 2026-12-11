import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { createMockResearch } from "../../lib/researchApi";
import { ago, metaSignal, ResearchResults, ResearchView, sampleLine, templateSignal, weighedLine, WhatLanded } from "./ResearchView";

describe("ResearchView", () => {
  it("starts with one quiet explanation and a single primary action", () => {
    const html = renderToStaticMarkup(<ResearchView locked={false} api={createMockResearch()} />);
    expect(html).toContain("Run research");
    expect(html).toContain("Nothing is read from X");
    expect(html.match(/type="submit"/g)).toHaveLength(1);
  });

  it("renders a run as hairline rows with the sample, formats, avoid line and comment voice", async () => {
    const api = createMockResearch();
    const run = await api.run("rust, local-first");
    const html = renderToStaticMarkup(<ResearchResults run={run} busy={null} onAddMeta={() => undefined} now={Date.parse(run.created_at) + 12 * 60_000} />);
    expect(html).toContain("From 42 captured posts in rust, local-first");
    expect(html).toContain("updated 12 min ago");
    expect(html).toContain("Number-led lesson");
    expect(html).toContain("Avoid now:");
    expect(html.match(/Add to voice/g)).toHaveLength(run.comment_metas.length);
    expect(html).not.toMatch(/rounded-full|rounded-2xl/);
  });

  it("marks added comment structures and keeps Add to voice idempotent", async () => {
    const api = createMockResearch();
    const run = await api.run("");
    const once = await api.addMeta(run.id, 0);
    const twice = await api.addMeta(run.id, 0);
    expect(twice.added).toEqual([0]);
    const html = renderToStaticMarkup(<ResearchResults run={once} busy={null} onAddMeta={() => undefined} />);
    expect(html).toContain("In your voice ✓");
    expect(html.match(/Add to voice/g)).toHaveLength(run.comment_metas.length - 1);
    await expect(api.addMeta("gone", 0)).rejects.toThrow("Run research again");
  });

  it("formats ages and sample lines calmly", () => {
    const now = Date.parse("2026-12-11T10:00:00Z");
    expect(ago("2026-12-11T10:00:00Z", now)).toBe("just now");
    expect(ago("2026-12-11T07:00:00Z", now)).toBe("3 h ago");
    expect(ago("2026-12-09T10:00:00Z", now)).toBe("2 days ago");
    const line = sampleLine({ id: "r", created_at: "2026-12-11T09:55:00Z", terms: [], sample_size: 9, top_size: 3, buckets: [], formats: [], comment_metas: [], avoid: [], added: [] }, now);
    expect(line).toBe("From 9 captured posts · top 3 compared with the rest · updated 5 min ago");
  });

  it("says what landed per reply structure and template in one muted line, with retire hints", () => {
    const m = { id: "m", name: "N", pattern: "p", uses: 9, measured: 6, hits: 4, hit_rate: 4 / 6, suggest_retire: false, retired: false };
    expect(metaSignal(m)).toBe("4 of 6 measured replies beat your usual · used 9 times");
    expect(metaSignal({ ...m, uses: 5, measured: 5, hits: 0, hit_rate: 0, suggest_retire: true })).toBe("0 of 5 measured replies beat your usual · consider retiring");
    expect(metaSignal({ ...m, uses: 1, measured: 1, hits: 1, hit_rate: null })).toBe("Used 1 time · too early to tell");
    expect(metaSignal({ ...m, uses: 0, measured: 0, hits: 0, hit_rate: null })).toBe("Not used in a sent reply yet");
    const t = { id: "t", name: "T", uses: 4, win_rate: 0.75, suggest_retire: false, retired: false };
    expect(templateSignal(t)).toBe("75% of posts beat your usual · used 4 times");
    expect(templateSignal({ ...t, uses: 3, win_rate: 0, suggest_retire: true })).toBe("0% of posts beat your usual · used 3 times · consider retiring");
    expect(templateSignal({ ...t, uses: 1, win_rate: null })).toBe("Used 1 time · waiting for 24h stats");
  });

  it("names what a run weighed besides captured posts, and nothing for older runs", () => {
    expect(weighedLine(undefined)).toBeNull();
    expect(weighedLine({ own_posts: 0, measured_replies: 0, prior_runs: 0 })).toBeNull();
    expect(weighedLine({ own_posts: 7, measured_replies: 0, prior_runs: 0 })).toBe("Also weighed 7 of your posts");
    expect(weighedLine({ own_posts: 7, measured_replies: 12, prior_runs: 1 })).toBe("Also weighed 7 of your posts, 12 measured replies and 1 earlier run");
  });

  it("renders What landed as flat rows with Retire, a Retired disclosure and earlier runs, no badges", async () => {
    const api = createMockResearch();
    const first = await api.run("rust");
    const second = await api.run("rust");
    expect(second.learned_from).toEqual({ own_posts: 7, measured_replies: 12, prior_runs: 1 });
    const learned = await api.retireMeta("m2", true);
    const html = renderToStaticMarkup(
      <WhatLanded learned={learned} currentRunId={second.id} busy={null} onRetireMeta={() => undefined} onRetireTemplate={() => undefined} now={Date.parse(first.created_at) + 60 * 60_000} />,
    );
    expect(html).toContain("What landed");
    expect(html).toContain("Early read from 7 of your posts with 24h stats.");
    expect(html).toContain("Posts with media reached 2.1x your usual.");
    expect(html).toContain("4 of 6 measured replies beat your usual");
    expect(html).toContain("75% of posts beat your usual");
    expect(html.match(/>Retire</g)).toHaveLength(4);
    expect(html).toContain("▸ Retired (1)");
    expect(html).toContain("Restore");
    expect(html).toContain("▸ Earlier runs (1)");
    expect(html.replace(/<[^>]+>/g, "")).toContain("1 h ago · 42 posts · Number-led lesson");
    expect(html).not.toMatch(/rounded-full|rounded-2xl|bg-(red|green|amber)/);
    const restored = await api.retireMeta("m2", false);
    expect(restored.metas.find((m) => m.id === "m2")?.retired).toBe(false);
    await expect(api.retireTemplate("gone", true)).rejects.toThrow();
  });

  it("stays out of the way when nothing has been learned yet", () => {
    const empty = { own_posts: 0, early: true, patterns: [], metas: [], templates: [], runs: [] };
    expect(renderToStaticMarkup(<WhatLanded learned={empty} busy={null} onRetireMeta={() => undefined} onRetireTemplate={() => undefined} />)).toBe("");
  });
});
