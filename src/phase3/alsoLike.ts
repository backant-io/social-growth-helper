import { useSyncExternalStore } from "react";

const STORE = "reply.also_like";
const readers = new Set<() => void>();

const isOn = () => localStorage.getItem(STORE) !== "off";

function subscribe(reader: () => void): () => void {
  readers.add(reader);
  return () => {
    readers.delete(reader);
  };
}

export function setAlsoLike(on: boolean): void {
  localStorage.setItem(STORE, on ? "on" : "off");
  readers.forEach((read) => read());
}

export function useAlsoLike(): boolean {
  return useSyncExternalStore(subscribe, isOn);
}
