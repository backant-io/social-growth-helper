import { beforeEach, expect, it, vi } from "vitest";
import * as apiModule from "../../lib/api";
import * as creatorApiModule from "../../lib/creatorApi";
import { createMockCreator } from "../../lib/creatorMock";
import { clearScreen, find, press, settle, show, type } from "../../test/screen";
import { resetCompose } from "./compose";
import { WritePage } from "./WritePage";

type Drop = (event: { payload: { type: "drop"; paths: string[]; position: { x: number; y: number } } }) => void;

const window_ = vi.hoisted((): { drop: Drop | null } => ({ drop: null }));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: async (handler: Drop) => {
      window_.drop = handler;
      return () => undefined;
    },
  }),
}));

let api: ReturnType<typeof createMockCreator>;
const text = () => document.body.textContent ?? "";
const dropOn = async (target: Element | null, name: string) => {
  document.elementFromPoint = () => target;
  window_.drop?.({ payload: { type: "drop", paths: [`/tmp/${name}`], position: { x: 1, y: 1 } } });
  await settle();
};

beforeEach(async () => {
  await clearScreen();
  resetCompose();
  api = createMockCreator();
  vi.spyOn(creatorApiModule, "creatorApi").mockImplementation(() => api);
  vi.spyOn(apiModule, "inTauri").mockReturnValue(true);
  await show(<WritePage tab="write" go={() => undefined} />);
  await vi.waitFor(() => expect(window_.drop).not.toBeNull());
  await type(find("textbox", "Post text"), "We shipped it.");
});

it("attaches a file that the user drops on the text, and no file that lands beside it", async () => {
  await dropOn(find("button", "Hook ideas"), "beside.png");
  expect(text()).not.toContain("beside.png");
  await dropOn(find("textbox", "Post text"), "chart.png");
  expect(text()).toContain("Image · chart.png");
});

it("changes nothing while the confirmation is open, and sends the media that the dialog showed", async () => {
  const publish = vi.spyOn(api, "publish");
  await dropOn(find("textbox", "Post text"), "chart.png");
  await press("button", "Post");
  await dropOn(find("textbox", "Post text"), "late.png");
  const dialog = find("dialog", "Post this to X?");
  expect(dialog.textContent).toContain("With 1 image");
  await press("button", "Post", dialog);
  expect(publish.mock.calls.map(([, words, media]) => [words, media])).toEqual([["We shipped it.", ["/tmp/chart.png"]]]);
  expect((await api.drafts())[0].media_paths).toEqual(["/tmp/chart.png"]);
});
