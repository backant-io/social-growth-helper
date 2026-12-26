import { useSyncExternalStore } from "react";
import { canEdit, outlineParts, queueEntries, savedEntries, threadTopic } from "../../lib/creator";
import { creatorApi, type CreatorApi } from "../../lib/creatorApi";
import { errorText } from "../../lib/errors";
import { publishOwnPost } from "../../lib/publishOwnPost";
import { splitPost } from "../../lib/splitPost";
import type { Generated, OgcDraft } from "../../lib/types";
import { afterPublishing, draftsOf, hasContent, isAllPosted, isOwnText, isPosted, isSameMedia, isStarted, keysOf, newPart, partOf, withFieldText, withoutParts, type Part } from "./parts";

const STORE = "write.compose";

export interface Source {
  handle: string | null;
  text: string;
}

export interface WriteStart {
  label: string;
  source: Source | null;
  asThread: boolean;
  place?: number;
  make: () => Promise<Generated>;
}

export type StartFromPost = (source: Source, candidate: () => Promise<string>) => void;

interface OpenVersions {
  start: WriteStart;
  mine: Part[][];
}

export type Versions = { kind: "none" } | ({ kind: "writing" } & OpenVersions) | ({ kind: "ready"; drafts: OgcDraft[] } & OpenVersions) | ({ kind: "failed"; reason: string } & OpenVersions);

export type Job = "posting" | "saving" | "queueing" | "attaching";
export type Done = { kind: "posted"; url: string | null; count: number } | { kind: "queued" } | { kind: "saved" };
export type Removed = { kind: "parts"; before: Part[]; words: string } | { kind: "list"; start: WriteStart; mine: Part[][]; drafts: OgcDraft[]; words: string };

export interface ComposeState {
  parts: Part[];
  versions: Versions;
  job: Job | null;
  error: string | null;
  done: Done | null;
  removed: Removed | null;
}

interface SavedPart {
  text: string;
  draftId: string | null;
  media: string[] | null;
}

const ownTextsOf = (versions: Versions) => (versions.kind === "none" ? [] : versions.mine);
const versionsOf = (versions: Versions) => (versions.kind === "ready" ? versions.drafts : []);
const idsOf = (drafts: OgcDraft[]) => drafts.map(({ id }) => id);

function draftsIn({ parts, versions, removed }: ComposeState): OgcDraft[] {
  const undo = removed?.kind === "list" ? [...draftsOf(removed.mine.flat()), ...removed.drafts] : draftsOf(removed?.before ?? []);
  return [...draftsOf(parts), ...draftsOf(ownTextsOf(versions).flat()), ...versionsOf(versions), ...undo];
}

function without(versions: Versions, parts: Part[]): Versions {
  if (versions.kind === "none") return versions;
  const mine = withoutParts(versions.mine, parts);
  const ids = new Set(parts.flatMap(({ draft, given }) => [draft?.id, given?.version]));
  return versions.kind === "ready" ? { ...versions, mine, drafts: versions.drafts.filter(({ id }) => !ids.has(id)) } : { ...versions, mine };
}

async function findLoose(api: CreatorApi, drafts: OgcDraft[]): Promise<OgcDraft[]> {
  const [stored, ...lists] = await Promise.all([api.drafts(idsOf(drafts)), api.queueList(), api.savesList()]);
  const listed = new Set(lists.flat().map(({ draft_id }) => draft_id));
  return stored.filter(({ id, status }) => canEdit(status) && !listed.has(id));
}

export async function discardLoose(api: CreatorApi, drafts: OgcDraft[]): Promise<void> {
  for (const { id } of await findLoose(api, drafts)) await api.discard(id);
}

function readSavedPart(value: unknown): SavedPart[] {
  if (typeof value !== "object" || value === null || !("text" in value) || typeof value.text !== "string") return [];
  const draftId = "draftId" in value && typeof value.draftId === "string" ? value.draftId : null;
  const media = "media" in value && Array.isArray(value.media) ? value.media.filter((path) => typeof path === "string") : null;
  return [{ text: value.text, draftId, media }];
}

export function readSavedParts(raw: string | null): SavedPart[] {
  if (!raw) return [];
  const value: unknown = JSON.parse(raw);
  return Array.isArray(value) ? value.flatMap(readSavedPart) : [];
}

export function createCompose(api: () => CreatorApi, storage: Pick<Storage, "getItem" | "setItem">) {
  const saved = readSavedParts(storage.getItem(STORE)).map((stored) => ({ ...stored, part: newPart(stored.text, { media: stored.media ?? [] }) }));
  let state: ComposeState = { parts: saved.length ? saved.map(({ part }) => part) : [newPart()], versions: { kind: "none" }, job: null, error: null, done: null, removed: null };
  let turn = 0;
  const readers = new Set<() => void>();

  const set = (patch: Partial<ComposeState>) => {
    state = { ...state, ...patch };
    storage.setItem(STORE, JSON.stringify(state.parts.map(({ text, media, draft }) => ({ text, media, draftId: draft?.id ?? null }))));
    readers.forEach((read) => read());
  };
  const fail = (e: unknown) => set({ error: errorText(e) });
  const change = (patch: Partial<ComposeState>) => {
    const before = draftsIn(state);
    set(patch);
    const kept = new Set(idsOf(draftsIn(state)));
    const dropped = before.filter(({ id }) => !kept.has(id));
    if (dropped.length) void discardLoose(api(), dropped).catch(fail);
  };
  const changePart = (key: number, patch: Partial<Part>) => set({ parts: state.parts.map((part) => (part.key === key ? { ...part, ...patch } : part)) });
  const isPosting = () => state.job === "posting";
  const ownTexts = () => withFieldText(ownTextsOf(state.versions), state.parts);
  const emptyField = () => change({ parts: [newPart()], versions: without(state.versions, state.parts), removed: null });

  function showResults(drafts: OgcDraft[]): boolean {
    const stored = new Map(drafts.map((draft) => [draft.id, draft]));
    const parts = state.parts.map((part) => (part.draft ? { ...part, draft: stored.get(part.draft.id) ?? null } : part));
    const isOut = isAllPosted(parts);
    set({ parts });
    change({ parts: afterPublishing(parts), versions: isOut ? without(state.versions, parts) : state.versions });
    return isOut;
  }

  async function connectSavedDrafts() {
    const ids = saved.flatMap(({ draftId }) => draftId ?? []);
    if (!ids.length) return;
    const stored = await api().drafts(ids);
    for (const { part, draftId, media } of saved) {
      const draft = stored.find(({ id }) => id === draftId);
      if (draft) changePart(part.key, { draft, ...(media ? {} : { media: draft.media_paths }) });
    }
    showResults(stored);
  }

  const connected = connectSavedDrafts().catch(fail);

  async function run(job: Job, work: () => Promise<Done | null>) {
    if (state.job) return;
    set({ job, error: null, done: null });
    try {
      await connected;
      const done = await work();
      set({ job: null, done });
    } catch (e) {
      set({ job: null, error: errorText(e) });
    }
  }

  async function storePart({ key, text, media, draft }: Part): Promise<OgcDraft> {
    const keep = (next: OgcDraft) => {
      changePart(key, { draft: next });
      return next;
    };
    let stored = draft ?? keep(await api().createBlank(null, text));
    if (stored.edited_text !== text) stored = keep(await api().edit(stored.id, text));
    if (!isSameMedia(stored.media_paths, media)) stored = keep(await api().setMedia(stored.id, media));
    return stored;
  }

  async function storeParts(): Promise<OgcDraft[]> {
    const drafts: OgcDraft[] = [];
    for (const part of state.parts) {
      if (isPosted(part) && part.draft) drafts.push(part.draft);
      else if (hasContent(part)) drafts.push(await storePart(part));
    }
    return drafts;
  }

  async function findRemovedParts(ids: string[]): Promise<string[]> {
    const [queued, savedDrafts] = await Promise.all([api().queueList(), api().savesList()]);
    const threads = [...queueEntries(queued).map(({ items }) => items), ...savedEntries(savedDrafts)].map((items) => items.map(({ draft_id }) => draft_id));
    return threads.filter((thread) => thread.some((id) => ids.includes(id))).flatMap((thread) => thread.filter((id) => !ids.includes(id)));
  }

  async function withoutRemovedParts(drafts: OgcDraft[], work: () => Promise<void>) {
    const removed = await findRemovedParts(idsOf(drafts));
    await work();
    for (const id of removed) await api().discard(id);
  }

  const findInQueue = async (ids: string[]) => (await api().queueList()).find(({ draft_id }) => ids.includes(draft_id));

  const putInQueue = (drafts: OgcDraft[]) =>
    withoutRemovedParts(drafts, async () => {
      const ids = idsOf(drafts);
      const when = (await findInQueue(ids))?.scheduled_for ?? null;
      if (ids.length === 1) await api().queueAdd(ids[0], when);
      else for (const item of await api().queueAddThread(ids)) await api().queueReschedule(item.id, when);
    });

  const putInDrafts = (drafts: OgcDraft[]) =>
    withoutRemovedParts(drafts, async () => {
      const thread = drafts.length > 1 ? drafts[0].id : null;
      for (const [index, draft] of drafts.entries()) await api().draftSave(draft.id, draft.viral_format_id, thread ? threadTopic(thread, index) : draft.topic_seed);
    });

  async function putAside() {
    const drafts = await storeParts();
    const isInAList = (await findLoose(api(), drafts)).length === 0 && (await findRemovedParts(idsOf(drafts))).length === 0;
    if (!isInAList) {
      const isQueued = drafts.some(isStarted) || (await findInQueue(idsOf(drafts)));
      await (isQueued ? putInQueue(drafts) : putInDrafts(drafts));
    }
    emptyField();
  }

  async function refresh() {
    await connected;
    let before: Part[];
    let stored: OgcDraft[];
    do {
      before = state.parts;
      const ids = idsOf(draftsOf(before));
      if (isPosting() || !ids.length) return;
      stored = await api().drafts(ids);
    } while (state.parts !== before);
    if (!isPosting()) showResults(stored);
  }

  const refreshNow = () => void refresh().catch(fail);

  function removePart(key: number) {
    const { parts, removed } = state;
    const left = parts.filter((part) => part.key !== key);
    const isText = parts.some((part) => part.key === key && hasContent(part));
    change({ parts: left.length ? left : [newPart()], done: null, removed: isText ? { kind: "parts", before: parts, words: "Part removed." } : removed });
  }

  return {
    get: () => state,
    subscribe(reader: () => void) {
      readers.add(reader);
      return () => {
        readers.delete(reader);
      };
    },
    refresh,
    write: (key: number, text: string) => {
      changePart(key, { text });
      if (state.done) set({ done: null });
    },
    addPart: () => {
      const part = newPart();
      set({ parts: [...state.parts, part] });
      return part.key;
    },
    removePart,
    async discardResult(key: number) {
      const draft = state.parts.find((part) => part.key === key)?.draft;
      if (!draft) return;
      try {
        await api().discard(draft.id);
        changePart(key, { draft: null });
        removePart(key);
      } catch (e) {
        fail(e);
      }
    },
    split(key: number, maxChars: number) {
      const cut = (part: Part) => splitPost(part.text, maxChars).map((text, index) => (index === 0 ? { ...part, text } : newPart(text)));
      set({ parts: state.parts.flatMap((part) => (part.key === key ? cut(part) : [part])), done: null });
    },
    async begin(start: WriteStart) {
      const mine = ++turn;
      change({ versions: { kind: "writing", start, mine: ownTexts() }, done: null, error: null });
      try {
        const { drafts } = await start.make();
        if (mine === turn) set({ versions: { kind: "ready", start, drafts, mine: ownTexts() } });
        else await discardLoose(api(), drafts);
      } catch (e) {
        if (mine === turn) set({ versions: { kind: "failed", start, reason: errorText(e), mine: ownTexts() } });
      }
    },
    closeVersions() {
      const { versions, parts, removed } = state;
      if (versions.kind === "none") return;
      turn++;
      const { start } = versions;
      const mine = withoutParts(versions.mine, parts);
      const closed: Removed = { kind: "list", start, mine: versions.mine, drafts: versionsOf(versions), words: "The list with your text is closed." };
      change({ versions: { kind: "none" }, removed: mine.flat().some(isOwnText) ? closed : removed });
    },
    pick(draft: OgcDraft) {
      const { versions, parts, job } = state;
      if (versions.kind !== "ready" || job) return;
      const { asThread, place, source } = versions.start;
      const beats = asThread ? outlineParts(draft.edited_text) : [draft.edited_text];
      const isInPlace = beats.length === 1 && parts.some((part) => part.place === place && !isPosted(part));
      const mediaAt = (index: number) => (source ? [] : (parts[index]?.media ?? []));
      const isVersion = (stored: OgcDraft) => versions.drafts.some(({ id }) => id === stored.id);
      const draftAt = (part: Part) => (part.draft && !isVersion(part.draft) ? part.draft : draft);
      const next = isInPlace
        ? parts.map((part) => (part.place === place ? newPart(beats[0], { place, media: part.media, draft: draftAt(part), given: { version: draft.id, text: beats[0] } }) : part))
        : beats.map((beat, index) => newPart(beat, { media: mediaAt(index), draft: beats.length === 1 ? draft : null, given: { version: draft.id, text: beat } }));
      const mine = ownTexts();
      const kept = new Set(idsOf(draftsOf(mine.flat())));
      set({ parts: next, versions: { ...versions, mine, drafts: versions.drafts.filter(({ id }) => !kept.has(id)) } });
    },
    pickOwnText(parts: Part[]) {
      const { versions, job } = state;
      if (versions.kind === "none" || job) return;
      set({ parts, versions: { ...versions, mine: ownTexts() } });
      refreshNow();
    },
    clear() {
      const { parts, versions, job, removed } = state;
      if (job) return;
      change({ parts: [newPart()], versions: without(versions, parts), done: null, error: null, removed: parts.some(hasContent) ? { kind: "parts", before: parts, words: "Cleared." } : removed });
    },
    undo() {
      const { removed, parts, versions, job } = state;
      if (!removed || job) return;
      if (removed.kind === "list") {
        const { start, mine, drafts } = removed;
        const isClosed = versions.kind === "none";
        change({ removed: null, versions: isClosed ? { kind: "ready", start, mine, drafts } : { ...versions, mine: [...withoutParts(mine, ownTextsOf(versions).flat()), ...ownTextsOf(versions)] } });
        return;
      }
      const old = keysOf(removed.before);
      const back = removed.before.map((before) => parts.find(({ key }) => key === before.key) ?? before);
      set({ removed: null, parts: [...back, ...parts.filter((part) => !old.has(part.key) && hasContent(part))] });
      refreshNow();
    },
    async open(drafts: OgcDraft[]) {
      if (state.job) throw new Error("Wait until Write has finished with the text in the field.");
      await connected;
      if (state.parts.some((part) => isOwnText(part) || part.media.length > 0)) {
        const inField = new Set(idsOf(draftsOf(state.parts)));
        if (drafts.some(({ id }) => inField.has(id))) return;
        await putAside();
      }
      change({ parts: drafts.map(partOf), error: null, done: null, removed: null });
    },
    attach: (key: number, paths: string[]) =>
      run("attaching", async () => {
        const part = state.parts.find((other) => other.key === key);
        if (!part || !paths.length) return null;
        const media = [...new Set([...part.media, ...paths])];
        await api().checkMedia(media);
        changePart(key, { media });
        return null;
      }),
    detach: (key: number, path: string) => set({ parts: state.parts.map((part) => (part.key === key ? { ...part, media: part.media.filter((other) => other !== path) } : part)) }),
    save: () =>
      run("saving", async () => {
        const drafts = await storeParts();
        const isOnX = drafts.some(isStarted);
        await (isOnX ? putInQueue(drafts) : putInDrafts(drafts));
        emptyField();
        return { kind: isOnX ? "queued" : "saved" };
      }),
    queue: () =>
      run("queueing", async () => {
        await putInQueue(await storeParts());
        emptyField();
        return { kind: "queued" };
      }),
    async prepare(): Promise<OgcDraft[]> {
      let drafts: OgcDraft[] = [];
      await run("saving", async () => {
        drafts = await storeParts();
        return null;
      });
      return state.error ? [] : drafts;
    },
    publish: (drafts: OgcDraft[]) =>
      run("posting", async () => {
        await withoutRemovedParts(drafts, async () => change({ removed: null }));
        const result = await publishOwnPost(api(), drafts);
        if (showResults(result.drafts)) return { kind: "posted", url: result.drafts[0].published_url, count: result.drafts.length };
        const isShown = state.parts.some(({ draft }) => draft?.status === "failed" || draft?.unknown_result);
        if (result.error && !isShown) throw new Error(result.error);
        return null;
      }),
  };
}

export type Compose = ReturnType<typeof createCompose>;

let instance: Compose | null = null;

export function compose(): Compose {
  instance ??= createCompose(creatorApi, localStorage);
  return instance;
}

export function resetCompose(): void {
  instance = null;
}

export function useCompose(): ComposeState {
  const store = compose();
  return useSyncExternalStore(store.subscribe, store.get, store.get);
}
