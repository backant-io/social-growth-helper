import fc from "fast-check";
import { describe, expect, it } from "vitest";
import { lineDiff } from "./textdiff";

const version = fc.array(fc.constantFrom("a", "b", "c", ""), { maxLength: 12 });

describe("lineDiff", () => {
  it("shows every line of both versions in order", () => {
    fc.assert(
      fc.property(version, version, (before, after) => {
        const lines = lineDiff(before, after);
        const textWithout = (hidden: string) => lines.filter(({ kind }) => kind !== hidden).map(({ text }) => text);
        expect(textWithout("add")).toEqual(before);
        expect(textWithout("remove")).toEqual(after);
      }),
    );
  });

  it("marks one new line as the only change", () => {
    fc.assert(
      fc.property(version, fc.nat(12), (before, position) => {
        const after = [...before.slice(0, position), "new", ...before.slice(position)];
        expect(lineDiff(before, after).filter(({ kind }) => kind !== "same")).toEqual([{ kind: "add", text: "new" }]);
      }),
    );
  });
});
