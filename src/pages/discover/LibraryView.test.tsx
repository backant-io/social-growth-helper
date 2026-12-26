import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { xPostUrl } from "../../lib/creator";
import { growthApi } from "../../lib/growthApi";
import { clearScreen, find, press, show, type } from "../../test/screen";
import type { Source } from "../write/compose";
import { asCandidate, ExcludeChips, LibraryView } from "./LibraryView";

beforeEach(clearScreen);

describe("Library", () => {
  it("saves a found post and starts a draft from it with one click", async () => {
    const started: Array<[Source, string]> = [];
    await show(<LibraryView onStart={(source, candidate) => void candidate().then((id) => started.push([source, id]))} />);
    await type(find("textbox", "Keyword or @handle"), "local-first");
    await press("button", "Search");
    const results = find("region", "Results for local-first");
    await press("button", "Write from this", results);
    expect(started).toEqual([[{ handle: "alicepark", text: "11 weeks of building a local-first sync engine. Here is what broke first:" }, "cand-lib-9001"]]);
    await press("button", "Save", results);
    find("button", "Saved", results);
    find("region", "Picked for you");
  });

  it("keeps the results of the last search when X cannot be searched yet", async () => {
    await show(<LibraryView onStart={() => undefined} />);
    await type(find("textbox", "Keyword or @handle"), "local-first");
    await press("button", "Search");
    const search = vi.spyOn(growthApi(), "librarySearch").mockResolvedValue({ query: "rust", kind: "keyword", hits: [], message: "You can search again in 40 seconds." });
    await type(find("textbox", "Keyword or @handle"), "rust");
    await press("button", "Search");
    expect(document.body.textContent).toContain("You can search again in 40 seconds.");
    find("button", "Write from this", find("region", "Results for local-first"));
    search.mockRestore();
    await press("button", "Search");
    find("region", "Results for rust");
    expect(document.body.textContent).not.toContain("You can search again");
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

  it("builds View on X only from a numeric status id", () => {
    expect(xPostUrl("webdevcody", "2134478339150651860")).toBe("https://x.com/webdevcody/status/2134478339150651860");
    expect(xPostUrl("webdevcody", "webdevcody-4h")).toBe("");
  });

  it("renders exclude chips as quiet removable pills", () => {
    const html = renderToStaticMarkup(<ExcludeChips exclude={["crypto", "@spam"]} onChange={() => undefined} />);
    expect(html).toContain("crypto");
    expect(html).toContain("@spam");
    expect(html).toContain('data-testid="library-exclude"');
    expect(html).toContain("in this search");
  });
});
