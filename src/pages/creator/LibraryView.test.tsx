import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { ExcludeChips, LibraryView, librarySignal } from "./LibraryView";

describe("Library", () => {
  it("renders search, exclude chips, and picked-for-you without a publish action", () => {
    const html = renderToStaticMarkup(<LibraryView locked={false} />);
    expect(html).toContain('placeholder="keyword or @handle"');
    expect(html).toContain("Exclude");
    expect(html).toContain("Picked for you");
    expect(html).toContain("Refresh picks");
    expect(html).toContain("Saving never posts");
    expect(html).toContain("Loading library");
    expect(html).not.toContain(">Publish<");
    expect(html).not.toContain(">Post<");
  });

  it("builds a muted metrics line for saved rows", () => {
    expect(librarySignal({ metrics: { likes: 1200, reposts: 0, replies: 0, bookmarks: 0, views: 90_000 } })).toBe("90K views · 1.2K likes");
    expect(librarySignal({ signal: "90K views · 1.6% eng" })).toBe("90K views · 1.6% eng");
  });

  it("renders exclude chips as quiet removable pills", () => {
    const html = renderToStaticMarkup(<ExcludeChips exclude={["crypto", "@spam"]} onChange={() => undefined} />);
    expect(html).toContain("crypto");
    expect(html).toContain("@spam");
    expect(html).toContain('data-testid="library-exclude"');
    expect(html).toContain("session only");
  });
});
