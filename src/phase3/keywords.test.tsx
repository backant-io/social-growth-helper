import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { KeywordField } from "./KeywordField";
import { addKeywords, firstSession, MAX_KEYWORDS, sameKeywords, sessionParams, toScoutFeed } from "./logic";

describe("Scout keyword session helpers", () => {
  it("opens the last feed again, and older sources as For You", () => {
    expect(toScoutFeed("keywords")).toBe("keywords");
    expect(toScoutFeed("following")).toBe("following");
    expect(toScoutFeed("watchlist")).toBe("watchlist");
    for (const old of ["both", "all", null, undefined]) expect(toScoutFeed(old)).toBe("for_you");
  });

  it("adds typed keywords without blanks or case-insensitive repeats", () => {
    expect(addKeywords(["rust"], " Rust , tauri v2,,  local-first   software ")).toEqual(["rust", "tauri v2", "local-first software"]);
    expect(addKeywords([], "x".repeat(100))[0]).toHaveLength(80);
    const full = Array.from({ length: MAX_KEYWORDS }, (_, i) => `k${i}`);
    expect(addKeywords(full, "one more")).toHaveLength(MAX_KEYWORDS);
  });

  it("compares keyword lists ignoring case", () => {
    expect(sameKeywords(["Rust", "tauri"], ["rust", "Tauri"])).toBe(true);
    expect(sameKeywords(["rust"], ["rust", "tauri"])).toBe(false);
  });

  it("sends keywords only with a keyword session", () => {
    expect(sessionParams("keywords", 20, 72, ["rust"])).toEqual({ feed_source: "keywords", max_duration_sec: 3600, max_posts: 400, stop_after_queued: 20, threshold: 72, keywords: ["rust"] });
    expect(sessionParams("for_you", 20, 72, ["rust"])).not.toHaveProperty("keywords");
  });

  it("uses the topics of the user in the first session, or the home feed without topics", () => {
    expect(firstSession(["rust"])).toMatchObject({ feed_source: "keywords", keywords: ["rust"], stop_after_queued: 20 });
    expect(firstSession([])).toMatchObject({ feed_source: "for_you" });
  });
});

describe("KeywordField", () => {
  it("renders each keyword as a removable chip with an add field", () => {
    const html = renderToStaticMarkup(<KeywordField keywords={["rust", "local-first software"]} onChange={() => undefined} />);
    expect(html).toContain('aria-label="Remove rust"');
    expect(html).toContain('aria-label="Remove local-first software"');
    expect(html).toContain('aria-label="Add keyword"');
    expect(html).toContain("Add keyword…");
    expect(html).not.toContain("keywords-reset");
    expect(html).not.toContain("Settings → General");
  });

  it("shows Reset to niches only when edited, and a hint when there are no keywords", () => {
    expect(renderToStaticMarkup(<KeywordField keywords={["wwdc"]} onChange={() => undefined} onReset={() => undefined} />)).toContain("Reset to niches");
    const empty = renderToStaticMarkup(<KeywordField keywords={[]} onChange={() => undefined} />);
    expect(empty).toContain("Settings → General");
    expect(empty).toContain("e.g. rust, local-first software");
  });
});
