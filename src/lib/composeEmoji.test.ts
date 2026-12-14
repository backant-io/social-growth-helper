import { describe, expect, it } from "vitest";
import { COMPOSE_EMOJI, insertAtCaret } from "./composeEmoji";

describe("compose emoji insert", () => {
  it("exposes a small fixed set", () => {
    expect(COMPOSE_EMOJI.length).toBeGreaterThanOrEqual(8);
    expect(COMPOSE_EMOJI).toContain("🔥");
    expect(COMPOSE_EMOJI).toContain("👍");
  });

  it("inserts at the caret and advances past the glyph", () => {
    expect(insertAtCaret("hello", "🔥", 5)).toEqual({ text: "hello🔥", caret: "hello🔥".length });
    expect(insertAtCaret("ab", "👍", 1)).toEqual({ text: "a👍b", caret: 1 + "👍".length });
  });

  it("replaces a selection and clamps out-of-range offsets", () => {
    expect(insertAtCaret("abcdef", "✨", 2, 5)).toEqual({ text: "ab✨f", caret: 2 + "✨".length });
    expect(insertAtCaret("hi", "🚀", -3, 99)).toEqual({ text: "🚀", caret: "🚀".length });
    expect(insertAtCaret("", "✅", 0)).toEqual({ text: "✅", caret: "✅".length });
  });
});
