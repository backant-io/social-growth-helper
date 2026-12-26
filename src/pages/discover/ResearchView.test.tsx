import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import { createMockResearch } from "../../lib/researchApi";
import { clearScreen, find, press, show, type } from "../../test/screen";
import { ResearchResults, ResearchView, sampleLine, weighedLine } from "./ResearchView";

beforeEach(clearScreen);

describe("ResearchView", () => {
  it("compares the posts of a topic and keeps an added reply structure", async () => {
    await show(<ResearchView onConnect={() => undefined} />);
    await type(find("textbox", "Topic"), "rust");
    await press("button", "Run research");
    expect(document.body.textContent).toContain("captured posts in rust");
    await press("button", "Add to voice");
    expect(document.body.textContent).toContain("In your voice ✓");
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

  it("says how many posts it compared", () => {
    const now = Date.parse("2026-12-11T10:00:00Z");
    const line = sampleLine({ id: "r", created_at: "2026-12-11T09:55:00Z", terms: [], sample_size: 9, top_size: 3, buckets: [], formats: [], comment_metas: [], avoid: [], added: [] }, now);
    expect(line).toBe("From 9 captured posts · top 3 compared with the rest · updated 5 min ago");
  });

  it("names what a run weighed besides captured posts, and nothing for older runs", () => {
    expect(weighedLine(undefined)).toBeNull();
    expect(weighedLine({ own_posts: 0, measured_replies: 0, prior_runs: 0 })).toBeNull();
    expect(weighedLine({ own_posts: 7, measured_replies: 0, prior_runs: 0 })).toBe("Also weighed 7 of your posts");
    expect(weighedLine({ own_posts: 7, measured_replies: 12, prior_runs: 1 })).toBe("Also weighed 7 of your posts, 12 measured replies and 1 earlier run");
  });
});
