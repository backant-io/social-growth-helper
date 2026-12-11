import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { createMockResearch } from "../../lib/researchApi";
import { ago, ResearchResults, ResearchView, sampleLine } from "./ResearchView";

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
});
