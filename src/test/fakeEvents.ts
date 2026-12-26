import { act } from "react";
import { vi } from "vitest";
import * as events from "../lib/api";
import { settle } from "./screen";

export function fakeEvents(): (name: string, payload: unknown) => Promise<void> {
  const listeners = new Map<string, Set<(payload: never) => void>>();
  vi.spyOn(events, "listen").mockImplementation(async (name, tell) => {
    const all = listeners.get(name) ?? new Set();
    listeners.set(name, all.add(tell));
    return () => void all.delete(tell);
  });
  return async (name, payload) => {
    await act(async () => listeners.get(name)?.forEach((tell) => tell(payload as never)));
    await settle();
  };
}
