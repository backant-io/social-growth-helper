import { useSyncExternalStore } from "react";
import { outlineParts, threadTopic } from "../../lib/creator";
import { creatorApi, type CreatorApi } from "../../lib/creatorApi";
import { errorText } from "../../lib/errors";
import { publishOwnPost } from "../../lib/publishOwnPost";
import type { Generated, OgcDraft } from "../../lib/types";

const STORE = "write.compose";

export interface Part {
  key: number;
  text: string;
  draft: OgcDraft | null;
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

export type Versions =
  | { kind: "none" }
  | { kind: "writing"; start: WriteStart }
  | { kind: "ready"; start: WriteStart; drafts: OgcDraft[]; mine: Part[] }
  | { kind: "failed"; start: WriteStart; reason: string };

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
const newPart = (text = "", draft: OgcDraft | null = null): Part => ({ key: ++lastKey, text, draft });

export const isPosted = (part: Part) => part.draft?.status === "published";
const isUntouchedVersion = ({ text, draft }: Part) => draft?.status === "variant" && draft.edit_distance === 0 && draft.edited_text === text;
const isOwnText = (parts: Part[]) => parts.some((part) => part.text.trim() && !isUntouchedVersion(part));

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
  const changePart = (key: number, patch: Partial<Part>) => set({ parts: state.parts.map((part) => (part.key === key ? { ...part, ...patch } : part)) });

  async function connectSavedDrafts() {
    if (!saved.some(({ draftId }) => draftId)) return;
    const stored = await api().drafts();
    const drafts = new Map(saved.map(({ part, draftId }) => [part.key, stored.find((draft) => draft.id === draftId) ?? null]));
    const parts = state.parts.map((part) => ({ ...part, draft: part.draft ?? drafts.get(part.key) ?? null }));
    set({ parts: parts.length && parts.every(isPosted) ? [newPart()] : parts });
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
    changePart(part.key, { draft });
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

  async function keepInDrafts() {
    const drafts = await storeParts();
    const thread = drafts.length > 1 ? drafts[0].id : null;
    for (const [index, draft] of drafts.entries()) await api().draftSave(draft.id, draft.viral_format_id, thread ? threadTopic(thread, index) : draft.topic_seed);
  }

  async function deleteUnusedVersions(versions: Versions) {
    if (versions.kind !== "ready") return;
    const used = new Set(state.parts.map((part) => part.draft?.id));
    const unused = versions.drafts.filter((draft) => draft.status === "variant" && draft.edit_distance === 0 && !used.has(draft.id));
    await Promise.all(unused.map((draft) => api().discard(draft.id)));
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
      set({ parts: parts.length ? parts : [newPart()] });
      if (part?.draft && !isPosted(part)) await api().discard(part.draft.id).catch((e) => set({ error: errorText(e) }));
    },
    async begin(start: WriteStart) {
      const mine = ++turn;
      const before = state.versions;
      set({ versions: { kind: "writing", start }, done: null, error: null });
      try {
        await deleteUnusedVersions(before);
        const { drafts } = await start.make();
        if (mine === turn) set({ versions: { kind: "ready", start, drafts, mine: isOwnText(state.parts) ? state.parts : [] } });
      } catch (e) {
        if (mine === turn) set({ versions: { kind: "failed", start, reason: errorText(e) } });
      }
    },
    closeVersions() {
      const { versions } = state;
      turn++;
      set({ versions: { kind: "none" } });
      void deleteUnusedVersions(versions).catch((e) => set({ error: errorText(e) }));
    },
    pick(draft: OgcDraft) {
      const { versions, parts } = state;
      if (versions.kind !== "ready") return;
      const beats = versions.start.asThread ? outlineParts(draft.edited_text) : [draft.edited_text];
      set({
        parts: beats.length > 1 ? beats.map((beat) => newPart(beat)) : [newPart(draft.edited_text, draft)],
        versions: { ...versions, mine: isOwnText(parts) ? parts : versions.mine },
      });
    },
    pickOwnText() {
      if (state.versions.kind === "ready" && state.versions.mine.length) set({ parts: state.versions.mine });
    },
    clear: () =>
      run("saving", async () => {
        const drafts = state.parts.flatMap((part) => (part.draft && !isPosted(part) ? [part.draft] : []));
        set({ parts: [newPart()] });
        await Promise.all(drafts.map((draft) => api().discard(draft.id)));
        return null;
      }),
    async open(drafts: OgcDraft[]) {
      if (isOwnText(state.parts) && !drafts.some((draft) => state.parts.some((part) => part.draft?.id === draft.id))) await keepInDrafts();
      set({ parts: drafts.map((draft) => newPart(draft.edited_text, draft)), versions: { kind: "none" }, error: null, done: null });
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
        await keepInDrafts();
        set({ parts: [newPart()] });
        return { kind: "saved" };
      }),
    queue: () =>
      run("queueing", async () => {
        const drafts = await storeParts();
        const when = (await api().queueList()).find((item) => item.draft_id === drafts[0].id)?.scheduled_for ?? null;
        if (drafts.length === 1) await api().queueAdd(drafts[0].id, when);
        else for (const item of await api().queueAddThread(drafts.map((draft) => draft.id))) await api().queueReschedule(item.id, when);
        set({ parts: [newPart()] });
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
        if (parts.filter((part) => part.text.trim()).every(isPosted)) {
          set({ parts: [newPart()] });
          return { kind: "posted", url: result.drafts[0].published_url, count: result.drafts.length };
        }
        set({ parts });
        const isShown = parts.some(({ draft }) => draft?.status === "failed" || draft?.unknown_result);
        if (result.error && !isShown) throw new Error(result.error);
        return null;
      }),
    async refresh() {
      if (state.job === "posting" || !state.parts.some((part) => part.draft)) return;
      const stored = await api().drafts();
      const parts = state.parts.map((part) => ({ ...part, draft: stored.find((draft) => draft.id === part.draft?.id) ?? part.draft }));
      set({ parts: parts.every(isPosted) ? [newPart()] : parts });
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
