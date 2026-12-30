import { beforeEach, describe, expect, it } from "vitest";
import type { Place } from "../../lib/place";
import { clearScreen, find, press, show } from "../../test/screen";
import { compose, resetCompose } from "../write/compose";
import { metaSignal, missingPostsLine, templateSignal, WhatWorkedPanel } from "./WhatWorkedPanel";

beforeEach(async () => {
  await clearScreen();
  resetCompose();
});

describe("What worked", () => {
  it("shows patterns, good and bad posts, and writes from a good one", async () => {
    const visited: Place[] = [];
    await show(<WhatWorkedPanel go={(place) => visited.push(place)} />);
    expect(document.body.textContent).toContain("Posts with media reached 2.1x your usual.");
    find("region", "Did worse than your usual");
    await press("button", "Write from this", find("region", "Did better than your usual"));
    expect(visited).toEqual([{ section: "write", tab: "write" }]);
    expect(compose().get().versions).toMatchObject({ start: { label: "From your post" } });
  });

  it("stops a reply structure and uses it again", async () => {
    await show(<WhatWorkedPanel go={() => undefined} />);
    await press("button", "Stop using", find("region", "Reply structures"));
    expect(document.body.textContent).toContain("Not in use (1)");
    await press("button", "Use again");
    expect(document.body.textContent).not.toContain("Not in use");
  });

  it("says exactly how many posts are missing", () => {
    expect(missingPostsLine({ mature_posts: 0 })).toBe("This page compares your own posts. It needs 3 more posts that are one day old.");
    expect(missingPostsLine({ mature_posts: 2 })).toBe("This page compares your own posts. It needs 1 more post that is one day old.");
    expect(missingPostsLine({ mature_posts: 3 })).toBeNull();
  });

  it("says how a structure and a template did", () => {
    const meta = { id: "m", name: "N", pattern: "p", uses: 9, measured: 6, hits: 4, hit_rate: 4 / 6, suggest_retire: false, retired: false };
    expect(metaSignal(meta)).toBe("4 of 6 replies did better than your usual");
    expect(metaSignal({ ...meta, hits: 0, hit_rate: 0, suggest_retire: true })).toBe("0 of 6 replies did better than your usual. You can stop using it");
    expect(metaSignal({ ...meta, uses: 1, hit_rate: null })).toBe("Used 1 time, too early to tell");
    expect(metaSignal({ ...meta, uses: 0, hit_rate: null })).toBe("Not used in a sent reply yet");
    const template = { id: "t", name: "T", uses: 4, win_rate: 0.75, suggest_retire: false, retired: false };
    expect(templateSignal(template)).toBe("75% of 4 times did better than your usual");
    expect(templateSignal({ ...template, uses: 1, win_rate: null })).toBe("Used 1 time, no numbers yet");
  });
});
