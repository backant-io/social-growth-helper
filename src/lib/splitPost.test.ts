import fc from "fast-check";
import { describe, expect, it } from "vitest";
import { postLength } from "./postLength";
import { splitPost } from "./splitPost";

const withoutSpaces = (text: string) => text.replace(/\s+/g, "");

describe("a text above the limit in parts", () => {
  it("keeps paragraphs and sentences together", () => {
    const first = "The first idea is short.";
    const second = "The second idea has two sentences. This is the other one, and it ends here.";
    expect(splitPost(`${first}\n\n${second}`, 80)).toEqual([first, second]);
    expect(splitPost(second, 60)).toEqual(["The second idea has two sentences.", "This is the other one, and it ends here."]);
  });

  it("does not make a very small part only because a sentence ends early", () => {
    const text = "Yes. This sentence is much longer than the first one and it does not end before the limit";
    expect(splitPost(text, 60)[0].length).toBeGreaterThan(40);
  });

  it("never cuts a link or an emoji with parts", () => {
    const link = `https://example.com/${"a".repeat(90)}`;
    expect(splitPost(`Read this ${link}`, 30)).toEqual(["Read this", link]);
    const family = "👨‍👩‍👧‍👦";
    expect(splitPost(family.repeat(20), 10).every((part) => part.length % family.length === 0)).toBe(true);
  });

  it("leaves a text below the limit as it is", () => {
    expect(splitPost("Short.\n\nBut two paragraphs.", 280)).toEqual(["Short.\n\nBut two paragraphs."]);
  });

  it("loses no word, and each part fits", () => {
    const word = fc.oneof(fc.string({ minLength: 1, maxLength: 30 }), fc.constantFrom("https://example.com/a/long/path", "例えば日本語の文章です。", "🚀", "End."));
    const space = fc.constantFrom(" ", "\n", "\n\n");
    fc.assert(
      fc.property(fc.array(fc.tuple(word, space), { minLength: 1, maxLength: 60 }), fc.integer({ min: 30, max: 80 }), (words, limit) => {
        const text = words.flat().join("");
        const parts = splitPost(text, limit);
        expect(withoutSpaces(parts.join(""))).toBe(withoutSpaces(text));
        for (const part of parts) expect(postLength(part)).toBeLessThanOrEqual(limit);
      }),
    );
  });
});
