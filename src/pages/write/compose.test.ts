import { expect, it, vi } from "vitest";
import { createMockCreator } from "../../lib/creatorMock";
import type { OgcDraft } from "../../lib/types";
import { createCompose } from "./compose";

const noStorage = { getItem: () => null, setItem: () => undefined };

it("a late answer with old drafts does not remove the text and the media that the user added", async () => {
  const api = createMockCreator();
  const store = createCompose(() => api, noStorage);
  const [{ key }] = store.get().parts;
  store.write(key, "We shipped.");
  await store.prepare();
  const old = api.allDrafts().map((draft) => ({ ...draft }));
  let answerLate = (_: OgcDraft[]) => {};
  vi.spyOn(api, "drafts").mockReturnValueOnce(new Promise((resolve) => (answerLate = resolve)));

  const refreshed = store.refresh();
  store.write(key, "We shipped it.");
  await store.attach(key, ["/tmp/a.png"]);
  answerLate(old);
  await refreshed;

  expect(store.get().parts[0]).toMatchObject({ text: "We shipped it.", media: ["/tmp/a.png"] });
});

it("reads a text that an older version of the app kept, with the image of its draft", async () => {
  const api = createMockCreator();
  const draft = await api.createBlank(null, "kept");
  await api.setMedia(draft.id, ["/tmp/a.png"]);
  const store = createCompose(() => api, { ...noStorage, getItem: () => JSON.stringify([{ text: "kept", draftId: draft.id }]) });
  await store.refresh();
  expect(store.get().parts).toMatchObject([{ text: "kept", media: ["/tmp/a.png"], draft: { id: draft.id } }]);
});

it("does not keep the drafts of an AI answer that comes after the user closed the list", async () => {
  const api = createMockCreator();
  const store = createCompose(() => api, noStorage);
  let answer = () => {};
  const isAsked = new Promise<void>((resolve) => (answer = resolve));
  const make = async () => {
    await isAsked;
    return api.assist("f", "hooks", "pricing");
  };
  const begun = store.begin({ label: "Hook ideas", source: null, asThread: false, make });
  store.closeVersions();
  answer();
  await begun;
  expect(api.allDrafts()).toEqual([]);
});
