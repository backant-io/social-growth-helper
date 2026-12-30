import { beforeEach, describe, expect, it } from "vitest";
import type { DiscoverTab, Place } from "../../lib/place";
import { clearScreen, find, press, show } from "../../test/screen";
import { compose, resetCompose } from "../write/compose";
import { DiscoverPage } from "./DiscoverPage";
import { templatesLine, viralSignal } from "./ViralPostsView";

const visited: Place[] = [];
const open = (tab: DiscoverTab) => show(<DiscoverPage tab={tab} go={(place) => visited.push(place)} />);

beforeEach(async () => {
  await clearScreen();
  resetCompose();
  visited.length = 0;
});

describe("Discover", () => {
  it("starts a draft in Write from a viral post with one click", async () => {
    await open("viral");
    await press("button", "Write from this");
    expect(visited).toEqual([{ section: "write", tab: "write" }]);
    const { versions } = compose().get();
    expect(versions).toMatchObject({ kind: "ready", start: { label: "From @alice" } });
  });

  it("starts a draft from the best post of a profile", async () => {
    await open("profiles");
    await press("button", "See what works");
    await press("button", "Read this profile");
    expect(document.body.textContent).toContain("Hooks that open with a number lead their best posts.");
    await press("button", "Write from this");
    expect(visited).toEqual([{ section: "write", tab: "write" }]);
    expect(compose().get().versions).toMatchObject({ kind: "ready", start: { label: "From @alicepark" } });
  });

  it("starts a draft from a format of Research", async () => {
    await open("research");
    await press("button", "Run research");
    await press("button", "Write from this", find("region", "Formats that work now"));
    expect(visited).toEqual([{ section: "write", tab: "write" }]);
    const { versions } = compose().get();
    expect(versions).toMatchObject({ kind: "ready", start: { label: "Number-led lesson" } });
  });

  it("makes templates from viral posts and says how many", async () => {
    await open("viral");
    await press("button", "Make templates from these");
    expect(find("tab", "Viral posts")).toBeTruthy();
    expect(document.body.textContent).toContain("1 new template.");
    expect(templatesLine({ created: 2, merged: 1, failed: 0, stopped_reason: null })).toBe("2 new templates, 1 matched ones you have.");
    expect(templatesLine({ created: 0, merged: 0, failed: 1, stopped_reason: "The AI does not answer." })).toBe("The AI does not answer.");
  });

  it("puts why a post went viral on one line", () => {
    expect(viralSignal({ metrics: { likes: 100, reposts: 0, replies: 0, bookmarks: 23, views: 45_000 }, author_followers: 1000, virality_score: 74 })).toBe("Virality 74 · 45x reach · 0.3% engagement · 23% saves");
  });
});
