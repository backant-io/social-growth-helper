import { useSyncExternalStore } from "react";
import { canEdit, entryDrafts, outlineParts, queueEntries, savedEntries, threadTopic } from "../../lib/creator";
import { creatorApi, type CreatorApi } from "../../lib/creatorApi";
import { errorText } from "../../lib/errors";
import { publishOwnPost, type PublishOutcome } from "../../lib/publishOwnPost";
import { splitPost } from "../../lib/splitPost";
import type { OgcDraft } from "../../lib/types";
import { afterPublishing, draftsOf, hasContent, isAllPosted, isOwnText, isPosted, isSameMedia, isStarted, newPart, partOf, placesAfter, putBack, withFieldText, withoutParts, type Part } from "./parts";
import { asClosed, draftsIn, eachPart, ownTextsOf, readWork, without, withNewDrafts, withoutDrafts, writeWork, type Removed, type Source, type Work, type WriteStart } from "./work";

export type { Source } from "./work";

const STORE = "write.compose";

export type StartFromPost = (source: Source, candidate: () => Promise<string>, topic?: string) => void;

export type Job = "posting" | "saving" | "queueing" | "attaching" | "opening";
export type Done = { kind: "posted"; url: string | null; count: number } | { kind: "queued" } | { kind: "saved" } | { kind: "stopped"; reason: string | null; left: string[] };

export interface ComposeState extends Work {
  job: Job | null;
  error: string | null;
  done: Done | null;
}

const idsOf = (drafts: OgcDraft[]) => drafts.map(({ id }) => id);
const isAllOnX = (drafts: OgcDraft[]) => drafts.every(({ status }) => status === "published");
const posted = (drafts: OgcDraft[]): Done => ({ kind: "posted", url: drafts[0].published_url, count: drafts.length });

async function findLoose(api: CreatorApi, drafts: OgcDraft[]): Promise<OgcDraft[]> {
  const [stored, ...lists] = await Promise.all([api.drafts(idsOf(drafts)), api.queueList(), api.savesList()]);
  const listed = new Set(lists.flat().map(({ draft_id }) => draft_id));
  return stored.filter(({ id, status }) => canEdit(status) && !listed.has(id));
}

export async function discardLoose(api: CreatorApi, drafts: OgcDraft[]): Promise<void> {
  for (const { id } of await findLoose(api, drafts)) await api.discard(id);
}

export function createCompose(api: () => CreatorApi, storage: Pick<Storage, "getItem" | "setItem">) {
  const { draftOf, ...saved } = readWork(storage.getItem(STORE));
  let state: ComposeState = { ...saved, job: null, error: null, done: null };
  let turn = 0;
  let isForgotten = false;
  let opening: Promise<void> | null = null;
  const readers = new Set<() => void>();

  const set = (patch: Partial<ComposeState>) => {
    state = { ...state, ...patch };
    if (!isForgotten) storage.setItem(STORE, writeWork(state));
    readers.forEach((read) => read());
  };
  const fail = (e: unknown) => set({ error: errorText(e) });
  const change = (patch: Partial<ComposeState>, inAList: OgcDraft[] = []) => {
    const before = draftsIn(state);
    set(patch);
    const kept = new Set(idsOf([...draftsIn(state), ...inAList]));
    const dropped = before.filter(({ id }) => !kept.has(id));
    if (dropped.length) void discardLoose(api(), dropped).catch(fail);
  };
  const changePart = (key: number, patch: Partial<Part>) => set({ parts: state.parts.map((part) => (part.key === key ? { ...part, ...patch } : part)) });
  const isPosting = () => state.job === "posting";
  const ownTexts = () => withFieldText(ownTextsOf(state.versions), state.parts);
  const emptyField = (removed: Removed[]) => change({ parts: [newPart()], versions: without(state.versions, state.parts), removed }, draftsOf(state.parts.filter(hasContent)));

  function showResults(drafts: OgcDraft[]): boolean {
    const stored = new Map(drafts.map((draft) => [draft.id, draft]));
    const parts = state.parts.map((part) => (part.draft ? { ...part, draft: stored.get(part.draft.id) ?? null } : part));
    const isOut = isAllPosted(parts);
    set({ parts });
    change({ parts: afterPublishing(parts), versions: isOut ? without(state.versions, parts) : state.versions });
    return isOut;
  }

  async function connectSavedDrafts() {
    if (!draftOf.size) return;
    const stored = await api().drafts([...new Set([...draftOf.values()].map(({ id }) => id))]);
    set(
      eachPart(state, (part) => {
        const link = draftOf.get(part.key);
        const draft = stored.find(({ id }) => id === link?.id);
        return draft && !part.draft ? { ...part, draft, media: link?.isMediaKnown ? part.media : draft.media_paths } : part;
      }),
    );
    showResults(stored);
  }

  let ready = connectSavedDrafts().catch(fail);

  async function run<T>(job: Job, work: () => Promise<T>): Promise<T | null> {
    if (state.job) return null;
    set({ job, error: null, done: null });
    try {
      await ready;
      const result = await work();
      set({ job: null });
      return result;
    } catch (e) {
      set({ job: null, error: errorText(e) });
      return null;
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
      const canWaitInQueue = drafts.every(({ edited_text }) => edited_text.trim()) && (await findInQueue(idsOf(drafts)));
      await (drafts.some(isStarted) || canWaitInQueue ? putInQueue(drafts) : putInDrafts(drafts));
    }
    emptyField(withNewDrafts(state.removed, state.parts));
  }

  async function openNow(drafts: OgcDraft[]) {
    if (state.job) throw new Error("Wait until Write has finished with the text in the field.");
    set({ job: "opening" });
    try {
      await ready;
      if (state.parts.some((part) => isOwnText(part) || part.media.length > 0)) {
        const inField = new Set(idsOf(draftsOf(state.parts)));
        if (drafts.some(({ id }) => inField.has(id))) return;
        await putAside();
      }
      change({ parts: drafts.map(partOf), error: null, done: null });
    } finally {
      set({ job: null });
    }
  }

  function showResultsOrReason({ drafts, error }: PublishOutcome): boolean {
    const isOut = showResults(drafts);
    const isShown = state.parts.some(({ draft }) => draft?.status === "failed");
    if (error && !isOut && !isShown) fail(error);
    return isOut;
  }

  async function publishPost(drafts: OgcDraft[]) {
    await run("posting", async () => {
      await withoutRemovedParts(drafts, async () => undefined);
      const result = await publishOwnPost(api(), drafts);
      if (showResultsOrReason(result)) change({ removed: [], done: posted(result.drafts) });
    });
  }

  async function publishThread(drafts: OgcDraft[]) {
    const sent = await run("posting", async () => {
      const ids = idsOf(drafts).join();
      const isInQueue = queueEntries(await api().queueList()).some((entry) => idsOf(entryDrafts(entry)).join() === ids);
      if (!isInQueue) await putInQueue(drafts);
      const { parts, removed } = state;
      emptyField([]);
      return { parts, removed };
    });
    if (!sent) return;
    const result = await publishOwnPost(api(), drafts);
    if (isAllOnX(result.drafts)) return set({ done: posted(result.drafts) });
    const removed = [...sent.removed, ...state.removed];
    if (state.job || state.parts.some(hasContent)) {
      const left = result.drafts.filter(({ status }) => status !== "published");
      const reason = left.find(({ status }) => status === "failed")?.error_message ?? result.error;
      return set({ removed, done: { kind: "stopped", reason, left: idsOf(left) } });
    }
    set({ parts: sent.parts, removed });
    showResultsOrReason(result);
  }

  async function forgetStoppedThread() {
    const { done } = state;
    if (done?.kind !== "stopped") return;
    const isInQueue = await findInQueue(done.left);
    if (!isInQueue && state.done === done) set({ done: null });
  }

  async function refresh() {
    await ready;
    await forgetStoppedThread();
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

  async function keepTextAfterImport() {
    turn++;
    await ready;
    const linked = idsOf(draftsIn(state));
    const inNewData = new Set(idsOf(await api().drafts(linked)));
    set(withoutDrafts(state, new Set(linked.filter((id) => !inNewData.has(id)))));
    await refresh();
  }

  const refreshNow = () => {
    ready = refresh().catch(fail);
  };

  function removePart(key: number) {
    const left = state.parts.filter((part) => part.key !== key);
    const gone = state.parts.filter((part) => part.key === key && hasContent(part));
    change({ parts: left.length ? left : [newPart()], done: null, removed: gone.length ? [...state.removed, { kind: "part", parts: gone }] : state.removed });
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
    keepTextAfterImport: () => keepTextAfterImport().catch(fail),
    forget: () => {
      isForgotten = true;
    },
    write: (key: number, text: string) => {
      changePart(key, { text });
      if (state.done && state.done.kind !== "stopped") set({ done: null });
    },
    addPart: () => {
      const part = newPart();
      set({ parts: [...state.parts, part] });
      return part.key;
    },
    removePart,
    split(key: number, maxChars: number) {
      const known = [...state.parts, ...state.removed.flatMap((entry) => (entry.kind === "list" ? [] : entry.parts))];
      const cut = (part: Part) => {
        const [first, ...others] = splitPost(part.text, maxChars);
        const places = placesAfter(part.place, known, others.length);
        return [{ ...part, text: first }, ...others.map((text, index) => newPart(text, { place: places[index] }))];
      };
      set({ parts: state.parts.flatMap((part) => (part.key === key ? cut(part) : [part])), done: null });
    },
    async begin(start: WriteStart) {
      const mine = ++turn;
      const isNextTry = "start" in state.versions && state.versions.start.make === start.make;
      const kept = isNextTry ? ownTexts().slice(-1) : withFieldText([], state.parts);
      const older = ownTexts().filter((text) => !kept.includes(text));
      const removed: Removed[] = older.length ? [...state.removed, { kind: "list", versions: { kind: "kept", mine: older } }] : state.removed;
      change({ versions: { kind: "writing", start, mine: kept }, removed, done: null, error: null });
      try {
        const { drafts } = await start.make(start.wish ?? "");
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
      const isOwnTextThere = withoutParts(versions.mine, parts).flat().some(isOwnText);
      change({ versions: { kind: "none" }, removed: isOwnTextThere ? [...removed, { kind: "list", versions: asClosed(versions) }] : removed });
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
      const gone = parts.filter(hasContent);
      change({ parts: [newPart()], versions: without(versions, parts), done: null, error: null, removed: gone.length ? [...removed, { kind: "all", parts: gone }] : removed });
    },
    undo() {
      const { removed, parts, versions, job } = state;
      const last = removed.at(-1);
      if (!last || job) return;
      const left = removed.slice(0, -1);
      if (last.kind === "list") {
        const mine = ownTextsOf(versions);
        change({ removed: left, versions: versions.kind === "none" ? last.versions : { ...versions, mine: [...withoutParts(last.versions.mine, mine.flat()), ...mine] } });
        return;
      }
      set({ removed: left, parts: putBack(parts, last.parts) });
      refreshNow();
    },
    open(drafts: OgcDraft[]): Promise<void> {
      opening ??= openNow(drafts).finally(() => {
        opening = null;
      });
      return opening;
    },
    attach: (key: number, paths: string[]) =>
      run("attaching", async () => {
        const part = state.parts.find((other) => other.key === key);
        if (!part || !paths.length) return;
        const media = [...new Set([...part.media, ...paths])];
        await api().checkMedia(media);
        changePart(key, { media });
      }),
    detach: (key: number, path: string) => set({ parts: state.parts.map((part) => (part.key === key ? { ...part, media: part.media.filter((other) => other !== path) } : part)) }),
    save: () =>
      run("saving", async () => {
        const drafts = await storeParts();
        const isOnX = drafts.some(isStarted);
        await (isOnX ? putInQueue(drafts) : putInDrafts(drafts));
        emptyField([]);
        set({ done: { kind: isOnX ? "queued" : "saved" } });
      }),
    queue: () =>
      run("queueing", async () => {
        await putInQueue(await storeParts());
        emptyField([]);
        set({ done: { kind: "queued" } });
      }),
    prepare: async (): Promise<OgcDraft[]> => (await run("saving", storeParts)) ?? [],
    publish: (drafts: OgcDraft[]) => (drafts.length > 1 ? publishThread(drafts) : publishPost(drafts)),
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

export function forgetCompose(): void {
  instance?.forget();
  localStorage.removeItem(STORE);
  resetCompose();
}

export async function keepTextAfterImport(): Promise<void> {
  await instance?.keepTextAfterImport();
}

export function useCompose(): ComposeState {
  const store = compose();
  return useSyncExternalStore(store.subscribe, store.get, store.get);
}
