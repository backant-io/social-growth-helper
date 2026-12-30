import { expect, it } from "vitest";
import { postLength } from "./postLength";
import cases from "./postLength.cases.json";

it.each(cases)("counts as X counts: $why", ({ text, length }) => {
  expect(postLength(text)).toBe(length);
});
