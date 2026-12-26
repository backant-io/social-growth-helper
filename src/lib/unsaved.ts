import { useSyncExternalStore } from "react";
import { useLoaded } from "./useLoaded";

export interface Unsaved<T> {
  read: () => T | null;
  write: (next: T | null) => void;
  settle: (sent: T | null) => void;
  subscribe: (reader: () => void) => () => void;
}

const stores: Array<{ write: (next: null) => void }> = [];

export function unsaved<T>(): Unsaved<T> {
  let value: T | null = null;
  const readers = new Set<() => void>();
  const store: Unsaved<T> = {
    read: () => value,
    write: (next) => {
      value = next;
      readers.forEach((reader) => reader());
    },
    settle: (sent) => {
      if (value === sent) store.write(null);
    },
    subscribe: (reader) => {
      readers.add(reader);
      return () => readers.delete(reader);
    },
  };
  stores.push(store);
  return store;
}

export function forgetUnsaved(): void {
  stores.forEach((store) => store.write(null));
}

export function useUnsaved<T>(store: Unsaved<T>): T | null {
  return useSyncExternalStore(store.subscribe, store.read, store.read);
}

export type Edits<T> = { [K in keyof T]?: { from: T[K]; to: T[K] } };

const isWords = (value: unknown): value is string[] => Array.isArray(value);
const isSame = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

export function hasWord(words: string[], word: string): boolean {
  return words.some((other) => other.toLowerCase() === word.toLowerCase());
}

function mergedWords(stored: string[], from: string[], to: string[]): string[] {
  const kept = to.filter((word) => hasWord(stored, word) || !hasWord(from, word));
  const addedElsewhere = stored.filter((word) => !hasWord(from, word) && !hasWord(to, word));
  return [...kept, ...addedElsewhere];
}

export function withEdits<T extends object>(stored: T, edits: Edits<T> | null): T {
  const next = { ...stored };
  if (!edits) return next;
  for (const key in edits) {
    const edit = edits[key];
    if (!edit || isSame(edit.from, edit.to)) continue;
    const [now, from, to]: unknown[] = [stored[key], edit.from, edit.to];
    if (isWords(now) && isWords(from) && isWords(to)) Object.assign(next, { [key]: mergedWords(now, from, to) });
    else next[key] = edit.to;
  }
  return next;
}

function addEdits<T extends object>(edits: Edits<T> | null, stored: T, part: Partial<T>): Edits<T> {
  const next: Edits<T> = { ...edits };
  for (const key in part) {
    const to = part[key];
    if (to !== undefined) next[key] = { from: stored[key], to };
  }
  return next;
}

function editsAfter<T extends object>(sent: Edits<T> | null, stored: T, now: Edits<T> | null): Edits<T> | null {
  if (!sent || !now) return now;
  const left = { ...now };
  for (const key in sent) {
    const edit = now[key];
    if (edit === sent[key]) delete left[key];
    else if (edit) left[key] = { from: stored[key], to: edit.to };
  }
  return Object.keys(left).length > 0 ? left : null;
}

async function clearSent<T extends object>(store: Unsaved<Edits<T>>, write: (sent: Edits<T> | null) => Promise<T>): Promise<T> {
  const sent = store.read();
  const stored = await write(sent);
  store.write(editsAfter(sent, stored, store.read()));
  return stored;
}

async function readAgain<T>(load: () => Promise<T>): Promise<T> {
  try {
    return await load();
  } catch (cause) {
    throw new Error("The app could not read the stored values.", { cause });
  }
}

export function storeEdits<T extends object>(store: Unsaved<Edits<T>>, load: () => Promise<T>, write: (value: T) => Promise<T>): Promise<T> {
  return clearSent(store, async (sent) => write(withEdits(await readAgain(load), sent)));
}

export function useEdits<T extends object>(stored: T | null, store: Unsaved<Edits<T>>) {
  const edits = useUnsaved(store);
  const value = stored && withEdits(stored, edits);
  return {
    value,
    isChanged: !isSame(value, stored),
    edit: (part: Partial<T>) => stored && store.write(addEdits(store.read(), stored, part)),
  };
}

export interface Setting<T> {
  value: T | null;
  stored: T | null;
  isChanged: boolean;
  error: string | null;
  reload: () => Promise<void>;
  edit: (part: Partial<T>) => void;
  save: (write: (value: T) => Promise<T>) => Promise<T>;
  replace: (write: () => Promise<T>) => Promise<T>;
}

export function useSetting<T extends object>(load: () => Promise<T>, store: Unsaved<Edits<T>>): Setting<T> {
  const { value: stored, error, reload, put } = useLoaded(load);
  const show = (result: T) => {
    put(result);
    return result;
  };
  return {
    ...useEdits(stored, store),
    stored,
    error,
    reload,
    save: (write) => storeEdits(store, load, async (value) => show(await write(value))),
    replace: (write) => clearSent(store, async () => show(await write())),
  };
}
