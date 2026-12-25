import { useSyncExternalStore } from "react";
import { canEdit, outlineParts, threadTopic } from "../../lib/creator";
import { creatorApi, type CreatorApi } from "../../lib/creatorApi";
import { errorText } from "../../lib/errors";
import { publishOwnPost } from "../../lib/publishOwnPost";
import type { Generated, OgcDraft } from "../../lib/types";

const STORE = "write.compose";

export interface Part {
  key: number;
  text: string;
  draft: OgcDraft | null;
  given: string | null;
}

export interface Source {
  handle: string | null;
  text: string;
}

export interface WriteStart {
  label: string;
  source: Source | null;
  asThread: boolean;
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

export interface ComposeState {
  parts: Part[];
  versions: Versions;
  job: Job | null;
  error: string | null;
  done: Done | null;
}

type SavedPart = { text: string; draftId: string | null };

let lastKey = 0;
const newPart = (text = "", draft: OgcDraft | null = null, given: string | null = null): Part => ({ key: ++lastKey, text, draft, given });

export const isPosted = (part: Part) => part.draft?.status === "published";
const isStarted = ({ status }: OgcDraft) => !canEdit(status);
const isAllPosted = (parts: Part[]) => parts.some(isPosted) && parts.every((part) => isPosted(part) || !part.text.trim());
const isOwnText = (parts: Part[]) => parts.some(({ text, draft, given }) => (text.trim() !== "" || Boolean(draft?.media_paths.length)) && text !== given);
const keysOf = (parts: Part[]) => new Set(parts.map(({ key }) => key));
const draftIdsOf = (parts: Part[]) => new Set(parts.map(({ draft }) => draft?.id));

function without(versions: Versions, parts: Part[]): Versions {
  if (versions.kind === "none") return versions;
  const keys = keysOf(parts);
  const ids = draftIdsOf(parts);
  const mine = versions.mine.filter((text) => !text.some(({ key }) => keys.has(key)));
  return versions.kind === "ready" ? { ...versions, mine, drafts: versions.drafts.filter(({ id }) => !ids.has(id)) } : { ...versions, mine };
}

async function findLoose(api: CreatorApi, drafts: OgcDraft[]): Promise<OgcDraft[]> {
  const lists = await Promise.all([api.queueList(), api.savesList()]);
  const listed = new Set(lists.flat().map(({ draft_id }) => draft_id));
  return drafts.filter(({ id, status }) => canEdit(status) && !listed.has(id));
}

export async function discardLoose(api: CreatorApi, drafts: OgcDraft[]): Promise<void> {
  for (const { id } of await findLoose(api, drafts)) await api.discard(id);
}

function isSavedPart(value: unknown): value is SavedPart {
  return typeof value === "object" && value !== null && "text" in value && typeof value.text === "string" && "draftId" in value && (value.draftId === null || typeof value.draftId === "string");
}

export function readSavedParts(raw: string | null): SavedPart[] {
  if (!raw) return [];
  const value: unknown = JSON.parse(raw);
  return Array.isArray(value) ? value.filter(isSavedPart) : [];
}

export function createCompose(api: () => CreatorApi, storage: Pick<Storage, "getItem" | "setItem">) {
  const saved = readSavedParts(storage.getItem(STORE)).map(({ text, draftId }) => ({ part: newPart(text), draftId }));
  let state: ComposeState = { parts: saved.length ? saved.map(({ part }) => part) : [newPart()], versions: { kind: "none" }, job: null, error: null, done: null };
  let turn = 0;
  const readers = new Set<() => void>();

  const set = (patch: Partial<ComposeState>) => {
    state = { ...state, ...patch };
    storage.setItem(STORE, JSON.stringify(state.parts.map(({ text, draft }) => ({ text, draftId: draft?.id ?? null }))));
    readers.forEach((read) => read());
  };
  const isPosting = () => state.job === "posting";
  const changePart = (key: number, patch: Partial<Part>) => set({ parts: state.parts.map((part) => (part.key === key ? { ...part, ...patch } : part)) });

  async function connectSavedDrafts() {
    if (!saved.some(({ draftId }) => draftId)) return;
    const stored = await api().drafts();
    const drafts = new Map(saved.map(({ part, draftId }) => [part.key, stored.find((draft) => draft.id === draftId) ?? null]));
    const parts = state.parts.map((part) => ({ ...part, draft: part.draft ?? drafts.get(part.key) ?? null }));
    set({ parts: isAllPosted(parts) ? [newPart()] : parts });
  }

  const emptyField = () => set({ parts: [newPart()], versions: without(state.versions, state.parts) });

  function ownTexts(): Part[][] {
    const { versions, parts } = state;
    const mine = versions.kind === "none" ? [] : versions.mine;
    if (!isOwnText(parts)) return mine;
    const keys = keysOf(parts);
    return [...mine.filter((text) => !text.some(({ key }) => keys.has(key))), parts];
  }

  async function run(job: Job, work: () => Promise<Done | null>) {
    if (state.job) return;
    set({ job, error: null, done: null });
    try {
      const done = await work();
      set({ job: null, done });
    } catch (e) {
      set({ job: null, error: errorText(e) });
    }
  }

  async function storePart(part: Part): Promise<OgcDraft> {
    if (part.draft && part.draft.edited_text === part.text) return part.draft;
    const draft = part.draft ? await api().edit(part.draft.id, part.text) : await api().createBlank(null, part.text);
    changePart(part.key, { draft, given: null });
    return draft;
  }

  async function storeParts(): Promise<OgcDraft[]> {
    const drafts: OgcDraft[] = [];
    for (const part of state.parts) {
      if (isPosted(part) && part.draft) drafts.push(part.draft);
      else if (part.text.trim()) drafts.push(await storePart(part));
    }
    return drafts;
  }

  async function putInQueue(drafts: OgcDraft[]) {
    const ids = drafts.map(({ id }) => id);
    const when = (await api().queueList()).find(({ draft_id }) => ids.includes(draft_id))?.scheduled_for ?? null;
    if (ids.length === 1) await api().queueAdd(ids[0], when);
    else for (const item of await api().queueAddThread(ids)) await api().queueReschedule(item.id, when);
  }

  async function keep(drafts: OgcDraft[]): Promise<Done> {
    if (drafts.some(isStarted)) {
      await putInQueue(drafts);
      return { kind: "queued" };
    }
    const thread = drafts.length > 1 ? drafts[0].id : null;
    for (const [index, draft] of drafts.entries()) await api().draftSave(draft.id, draft.viral_format_id, thread ? threadTopic(thread, index) : draft.topic_seed);
    return { kind: "saved" };
  }

  function discardUnusedVersions() {
    const { versions, parts } = state;
    if (versions.kind !== "ready") return;
    const used = draftIdsOf([...parts, ...versions.mine.flat()]);
    void discardLoose(api(), versions.drafts.filter(({ id }) => !used.has(id))).catch((e) => set({ error: errorText(e) }));
  }

  void connectSavedDrafts().catch((e) => set({ error: errorText(e) }));

  return {
    get: () => state,
    subscribe(reader: () => void) {
      readers.add(reader);
      return () => {
        readers.delete(reader);
      };
    },
    write: (key: number, text: string) => {
      changePart(key, { text });
      if (state.done) set({ done: null });
    },
    addPart: () => {
      const part = newPart();
      set({ parts: [...state.parts, part] });
      return part.key;
    },
    async removePart(key: number) {
      const part = state.parts.find((other) => other.key === key);
      const parts = state.parts.filter((other) => other.key !== key);
      set({ parts: parts.length ? parts : [newPart()], versions: part ? without(state.versions, [part]) : state.versions });
      if (part?.draft && !isPosted(part)) await api().discard(part.draft.id).catch((e) => set({ error: errorText(e) }));
    },
    async begin(start: WriteStart) {
      const mine = ++turn;
      discardUnusedVersions();
      set({ versions: { kind: "writing", start, mine: ownTexts() }, done: null, error: null });
      try {
        const { drafts } = await start.make();
        if (mine === turn) set({ versions: { kind: "ready", start, drafts, mine: ownTexts() } });
      } catch (e) {
        if (mine === turn) set({ versions: { kind: "failed", start, reason: errorText(e), mine: ownTexts() } });
      }
    },
    closeVersions() {
      turn++;
      discardUnusedVersions();
      set({ versions: { kind: "none" } });
    },
    pick(draft: OgcDraft) {
      const { versions, job } = state;
      if (versions.kind !== "ready" || job) return;
      const beats = versions.start.asThread ? outlineParts(draft.edited_text) : [draft.edited_text];
      const mine = ownTexts();
      const kept = draftIdsOf(mine.flat());
      set({
        parts: beats.length > 1 ? beats.map((beat) => newPart(beat, null, beat)) : [newPart(draft.edited_text, draft, draft.edited_text)],
        versions: { ...versions, mine, drafts: versions.drafts.filter(({ id }) => !kept.has(id)) },
      });
    },
    pickOwnText(parts: Part[]) {
      const { versions, job } = state;
      if (versions.kind !== "none" && !job) set({ parts, versions: { ...versions, mine: ownTexts() } });
    },
    clear: () =>
      run("saving", async () => {
        const drafts = state.parts.flatMap(({ draft }) => draft ?? []);
        emptyField();
        await discardLoose(api(), drafts);
        return null;
      }),
    async open(drafts: OgcDraft[]) {
      if (state.job) throw new Error("Wait until Write has finished with the text in the field.");
      if (isOwnText(state.parts)) {
        const inField = draftIdsOf(state.parts);
        if (drafts.some(({ id }) => inField.has(id))) return;
        const mine = await storeParts();
        if ((await findLoose(api(), mine)).length) await keep(mine);
        emptyField();
      }
      set({ parts: drafts.map((draft) => newPart(draft.edited_text, draft)), error: null, done: null });
    },
    attach: (key: number, paths: string[]) =>
      run("attaching", async () => {
        const part = state.parts.find((other) => other.key === key);
        if (!part || !paths.length) return null;
        const draft = await storePart(part);
        changePart(key, { draft: await api().setMedia(draft.id, [...draft.media_paths, ...paths]) });
        return null;
      }),
    detach: (key: number, path: string) =>
      run("attaching", async () => {
        const draft = state.parts.find((part) => part.key === key)?.draft;
        if (draft) changePart(key, { draft: await api().setMedia(draft.id, draft.media_paths.filter((other) => other !== path)) });
        return null;
      }),
    save: () =>
      run("saving", async () => {
        const done = await keep(await storeParts());
        emptyField();
        return done;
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
        const result = await publishOwnPost(api(), drafts);
        const after = new Map(result.drafts.map((draft) => [draft.id, draft]));
        const parts = state.parts.map((part) => ({ ...part, draft: after.get(part.draft?.id ?? "") ?? part.draft }));
        if (isAllPosted(parts)) {
          emptyField();
          return { kind: "posted", url: result.drafts[0].published_url, count: result.drafts.length };
        }
        set({ parts });
        const isShown = parts.some(({ draft }) => draft?.status === "failed" || draft?.unknown_result);
        if (result.error && !isShown) throw new Error(result.error);
        return null;
      }),
    async refresh() {
      if (isPosting() || !state.parts.some((part) => part.draft)) return;
      let before: Part[];
      let stored: OgcDraft[];
      do {
        before = state.parts;
        stored = await api().drafts();
      } while (state.parts !== before);
      if (isPosting()) return;
      const parts = before.map((part) => ({ ...part, draft: stored.find((draft) => draft.id === part.draft?.id) ?? part.draft }));
      if (isAllPosted(parts)) emptyField();
      else set({ parts });
    },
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
