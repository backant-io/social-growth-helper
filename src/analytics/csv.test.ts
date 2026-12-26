import fc from "fast-check";
import { expect, it } from "vitest";
import { serializeWidgetCsv } from "./csv";

const exportCell = (value: string | number) =>
  serializeWidgetCsv({ columns: ["a"], rows: [{ a: value }], row_count: 1, truncated: false, window_days: 30, covers: null, executed_view: "" }).slice("a\r\n".length);

it("exports each number as a number", () => {
  expect(exportCell(-0.00000029)).toBe("-2.9e-7");
  fc.assert(
    fc.property(fc.double({ noNaN: true, noDefaultInfinity: true }), (value) => {
      expect(Number(exportCell(value)) === value).toBe(true);
    }),
  );
});

it("protects each text that can start a formula", () => {
  fc.assert(
    fc.property(fc.constantFrom("=", "+", "-", "@"), fc.stringMatching(/^[A-Z(][A-Z0-9()]{0,8}$/), (sign, rest) => {
      expect(exportCell(sign + rest)).toBe(`'${sign}${rest}`);
    }),
  );
  expect(exportCell("-2.9e-7")).toBe("'-2.9e-7");
});
