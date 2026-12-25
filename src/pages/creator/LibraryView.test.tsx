import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { xPostUrl } from "../../lib/creator";
import { growthApi } from "../../lib/growthApi";
import { asCandidate, ExcludeChips, LibraryView, librarySignal } from "./LibraryView";

describe("Library", () => {
  it("renders search, exclude chips, and picked-for-you without a publish action", () => {
    const html = renderToStaticMarkup(<LibraryView locked={false} />);
    expect(html).toContain('placeholder="keyword or @handle"');
    expect(html).toContain("Exclude");
    expect(html).toContain("Picked for you");
    expect(html).toContain("Refresh picks");
    expect(html).toContain("Save and Rewrite never post");
    expect(html).toContain("Loading library");
    expect(html).not.toContain(">Publish<");
    expect(html).not.toContain(">Post<");
  });

  it("asks for new picks only when the user selects Refresh picks", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const picked = vi.spyOn(growthApi(), "libraryPicked");
    const el = document.createElement("div");
    const root = createRoot(el);
    await act(async () => root.render(<LibraryView locked={false} />));
    expect(picked.mock.calls).toEqual([[false]]);
    await act(async () => [...el.querySelectorAll("button")].find((b) => b.textContent === "Refresh picks")?.click());
    expect(picked.mock.calls).toEqual([[false], [true]]);
    await act(async () => root.unmount());
    vi.unstubAllGlobals();
  });

  it("documents Rewrite → Compose without Post/Publish when onRewrite is wired", () => {
    const html = renderToStaticMarkup(<LibraryView locked={false} onRewrite={() => undefined} />);
    expect(html).toContain("Save and Rewrite never post");
    expect(html).toContain("Rewrite opens Compose with editable drafts");
    expect(html).not.toContain(">Publish<");
    expect(html).not.toContain(">Post<");
  });

  it("maps a library row into candidate fields for rewrite", () => {
    expect(
      asCandidate({
        post_id: "42",
        handle: "naval",
        text: "Specific knowledge",
        metrics: { likes: 1, reposts: 0, replies: 0, bookmarks: 0, views: 100 },
        author_name: "Naval",
        avatar_url: null,
        posted_at: "2026-12-01T00:00:00Z",
      }),
    ).toEqual({
      post_id: "42",
      handle: "naval",
      text: "Specific knowledge",
      metrics: { likes: 1, reposts: 0, replies: 0, bookmarks: 0, views: 100 },
      author_name: "Naval",
      avatar_url: null,
      posted_at: "2026-12-01T00:00:00Z",
    });
  });

  it("builds a muted metrics line for saved rows", () => {
    expect(librarySignal({ metrics: { likes: 1200, reposts: 0, replies: 0, bookmarks: 0, views: 90_000 } })).toBe("90K views · 1.2K likes");
    expect(librarySignal({ signal: "90K views · 1.6% eng" })).toBe("90K views · 1.6% eng");
  });

  it("builds View on X only from a numeric status id", () => {
    expect(xPostUrl("webdevcody", "2134478339150651860")).toBe("https://x.com/webdevcody/status/2134478339150651860");
    expect(xPostUrl("webdevcody", "webdevcody-4h")).toBe("");
  });

  it("renders exclude chips as quiet removable pills", () => {
    const html = renderToStaticMarkup(<ExcludeChips exclude={["crypto", "@spam"]} onChange={() => undefined} />);
    expect(html).toContain("crypto");
    expect(html).toContain("@spam");
    expect(html).toContain('data-testid="library-exclude"');
    expect(html).toContain("session only");
  });
});
