import { afterEach, beforeAll, describe, expect, it } from "vitest";
import extract from "../../src-tauri/src/analytics/extract.rs?raw";
import postMetrics from "../../src-tauri/src/analytics/post_metrics.rs?raw";

const OWN_POST = "9001";

function runOnPage(source: string, name: string, html: string, path: string): Record<string, unknown> {
  const script = source.split(`pub const ${name}: &str = r#"`)[1]?.split('"#;')[0];
  if (!script) throw new Error(`${name} is not in the Rust source`);
  window.history.replaceState(null, "", path);
  document.body.innerHTML = html;
  const result: unknown = new Function(`return ${script}`)();
  if (typeof result !== "object" || result === null) throw new Error(`${name} returned no object`);
  return { ...result };
}

function article(author: string, id: string, likes: string, views: string): string {
  return `<article data-testid="tweet">
    <a href="/${author}/status/${id}"><time datetime="2026-01-02T00:00:00Z">1h</time></a>
    <div data-testid="tweetText">text of ${author}</div>
    <button data-testid="like" aria-label="${likes} Likes. Like"></button>
    <a href="/${author}/status/${id}/analytics" aria-label="${views} views. View post analytics"></a>
  </article>`;
}

describe("scripts that read X pages", () => {
  beforeAll(() => {
    Object.defineProperty(HTMLElement.prototype, "innerText", { configurable: true, get(this: HTMLElement) { return this.textContent; } });
  });

  afterEach(() => {
    document.body.innerHTML = "";
  });

  const followers = (html: string) => runOnPage(extract, "PROFILE_TIMELINE_DOM_JS", html, "/me").followersText;

  it("read the count of all followers from the profile", () => {
    expect(followers('<a href="/me/verified_followers">2,157 Followers</a>')).toBe("2,157 Followers");
    expect(followers('<a href="/me/verified_followers">527 Verified Followers</a><a href="/me/followers">2,157 Followers</a>')).toBe("2,157 Followers");
    expect(followers('<a href="/me/verified_followers">527 verifizierte Follower</a><a href="/me/followers">2.157 Follower</a>')).toBe("2.157 Follower");
    expect(followers('<a href="/me/verified_followers">Verified Followers</a><a href="/me/followers">Followers</a>')).toBeNull();
  });

  const read = (html: string, path = `/me/status/${OWN_POST}/analytics`) => runOnPage(postMetrics, "POST_ANALYTICS_DOM_JS", html, path);

  it("read the counters of the reply, not of the post above it", () => {
    const page = read(article("author", "5000", "12000", "900000") + article("me", OWN_POST, "7", "310"));
    expect(page).toMatchObject({ found: true, likes: "7 Likes. Like", impressions: "310 views. View post analytics", tweetText: "text of me" });
  });

  it("give no counters when only the post above the reply is on the page", () => {
    const page = read(article("author", "5000", "12000", "900000"));
    expect(page).toMatchObject({ likes: null, impressions: null, tweetText: null, gone: false });
  });

  it("give no counters when X opens a page that is not a post", () => {
    const page = read(`${article("author", "5000", "12000", "900000")}<p>Impressions 900000</p>`, "/home");
    expect(page).toMatchObject({ found: false, likes: null, impressions: null, tweetText: null, bodySnippet: "" });
  });
});
