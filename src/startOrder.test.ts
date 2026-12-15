import { expect, it } from "vitest";

it("gives the preview its default settings when the app loads first, as in pnpm dev", async () => {
  await import("./App");
  const { createMockAutoDm } = await import("./lib/autoDmMock");
  expect(await createMockAutoDm().settings()).toEqual({ enabled: false, daily_cap: 5 });
});
