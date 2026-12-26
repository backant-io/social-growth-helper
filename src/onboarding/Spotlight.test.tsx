import { beforeEach, expect, it, vi } from "vitest";
import { clearScreen, find, key, show } from "../test/screen";
import { Spotlight } from "./Spotlight";

const back = vi.fn();
const next = vi.fn();
const skip = vi.fn();

beforeEach(async () => {
  await clearScreen();
  for (const mock of [back, next, skip]) mock.mockReset();
  await show(<Spotlight target="nav-write" title="Write" body="Type a post." index={1} total={8} onNext={next} onBack={back} onSkip={skip} />);
});

it("leaves Enter to the button that has the focus", async () => {
  for (const name of ["Back", "Skip setup"]) await key(find("button", name), { key: "Enter" });
  expect(next).not.toHaveBeenCalled();
});

it("goes to the next card with Enter when no button has the focus", async () => {
  await key(document.body, { key: "Enter" });
  expect(next).toHaveBeenCalledTimes(1);
});
