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
    return api.assist("f", "hooks", "pricing", null, "");
  };
  const begun = store.begin({ label: "Hook ideas", source: null, asThread: false, make });
  store.closeVersions();
  answer();
  await begun;
  expect(api.allDrafts()).toEqual([]);
});

it("two fast clicks on Continue store the text of the field one time", async () => {
  const api = createMockCreator();
  const other = await api.createBlank(null, "other");
  await api.draftSave(other.id, null, "");
  const store = createCompose(() => api, noStorage);
  store.write(store.get().parts[0].key, "mine new");
  await Promise.all([store.open([other]), store.open([other])]);
  expect((await api.savesList()).map(({ draft }) => draft.edited_text).sort()).toEqual(["mine new", "other"]);
  expect(store.get()).toMatchObject({ parts: [{ text: "other" }], job: null });
});

it("nothing can change the field while a different draft opens", async () => {
  const api = createMockCreator();
  const other = await api.createBlank(null, "other");
  const store = createCompose(() => api, noStorage);
  const opened = store.open([other]);
  expect(store.get().job).toBe("opening");
  await opened;
  expect(store.get().job).toBeNull();
});

it("leaves a part that goes out alone when the lists of the app answer late", async () => {
  const api = createMockCreator(() => new Promise(() => undefined));
  const list = api.queueList;
  vi.spyOn(api, "queueList").mockImplementation(async () => {
    for (let turn = 0; turn < 20; turn++) await Promise.resolve();
    return list();
  });
  const discard = vi.spyOn(api, "discard");
  const store = createCompose(() => api, noStorage);
  store.write(store.get().parts[0].key, "one");
  store.write(store.addPart(), "two");
  void store.publish(await store.prepare());
  await vi.waitFor(async () => expect((await api.threadProgress())[0]?.parts[0].state.kind).toBe("goes_out"));
  for (let turn = 0; turn < 100; turn++) await Promise.resolve();
  expect(discard).not.toHaveBeenCalled();
  expect(store.get().error).toBeNull();
});

it("deletes the draft of a part that the user made empty", async () => {
  const api = createMockCreator();
  const store = createCompose(() => api, noStorage);
  store.write(store.get().parts[0].key, "one");
  const second = store.addPart();
  store.write(second, "two");
  await store.prepare();
  store.write(second, "");
  await store.save();
  await vi.waitFor(() => expect(api.allDrafts().map(({ edited_text }) => edited_text)).toEqual(["one"]));
});
