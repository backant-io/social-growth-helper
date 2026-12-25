import { expect, it, vi } from "vitest";
import { createMockCreator } from "../../lib/creatorMock";
import type { OgcDraft } from "../../lib/types";
import { createCompose } from "./compose";

it("a late answer with old drafts does not remove the media that the user added", async () => {
  const api = createMockCreator();
  const store = createCompose(() => api, { getItem: () => null, setItem: () => undefined });
  const [{ key }] = store.get().parts;
  store.write(key, "We shipped.");
  await store.prepare();
  const old = (await api.drafts()).map((draft) => ({ ...draft }));
  let answerLate = (_: OgcDraft[]) => {};
  vi.spyOn(api, "drafts").mockReturnValueOnce(new Promise((resolve) => (answerLate = resolve)));

  const refreshed = store.refresh();
  await store.attach(key, ["/tmp/a.png"]);
  answerLate(old);
  await refreshed;

  expect(store.get().parts[0].draft?.media_paths).toEqual(["/tmp/a.png"]);
});
