import { beforeEach, expect, it, vi } from "vitest";

const { check } = vi.hoisted(() => ({ check: vi.fn() }));
vi.mock("@tauri-apps/plugin-updater", () => ({ check }));
vi.mock("@tauri-apps/plugin-process", () => ({ relaunch: vi.fn() }));
vi.mock("./api", () => ({ inTauri: () => true }));
import { checkForAppUpdate } from "./updater";

beforeEach(() => {
  check.mockReset();
});

it("a repository without a release is not an error for the user", async () => {
  check.mockRejectedValue("Could not fetch a valid release JSON from the remote");
  expect(await checkForAppUpdate()).toEqual({ kind: "up-to-date" });
});

it("a bad signature stays an error", async () => {
  check.mockRejectedValue("The signature was created with a different key");
  expect(await checkForAppUpdate()).toEqual({ kind: "error", message: "The signature was created with a different key" });
});
