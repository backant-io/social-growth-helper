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

export interface Setting<T> {
  value: T | null;
  isChanged: boolean;
  error: string | null;
  reload: () => Promise<void>;
  edit: (next: T) => void;
  save: (write: (value: T) => Promise<unknown>) => Promise<string>;
}

export function useSetting<T>(load: () => Promise<T>, store: Unsaved<T>): Setting<T> {
  const stored = useLoaded(load);
  const typed = useUnsaved(store);
  const value = typed ?? stored.value;
  return {
    value,
    isChanged: typed !== null,
    error: stored.error,
    reload: stored.reload,
    edit: store.write,
    save: async (write) => {
      if (value === null) throw new Error("The stored values are not read yet.");
      await write(value);
      await stored.reload();
      store.settle(typed);
      return "Saved.";
    },
  };
}
