import { useSyncExternalStore } from "react";
import { inTauri, listen } from "./api";

export interface NeedsAnswer {
  draft_id: string;
  kind: "reply" | "quote" | "post";
  handle: string | null;
  post_url: string | null;
  text: string;
  media_paths: string[];
  reason: string | null;
}

interface Waiting {
  items: NeedsAnswer[];
  error: string | null;
}

let waiting: Waiting = { items: [], error: null };
const readers = new Set<() => void>();

async function read(): Promise<Waiting> {
  const { invoke } = await import("@tauri-apps/api/core");
  try {
    return { items: await invoke<NeedsAnswer[]>("needs_answer"), error: null };
  } catch (e) {
    return { items: waiting.items, error: e instanceof Error ? e.message : String(e) };
  }
}

export async function refreshNeedsAnswer(): Promise<void> {
  if (!inTauri()) return;
  waiting = await read();
  readers.forEach((reader) => reader());
}

function subscribe(reader: () => void): () => void {
  readers.add(reader);
  const off = listen("publish:update", () => void refreshNeedsAnswer());
  void refreshNeedsAnswer();
  return () => {
    readers.delete(reader);
    void off.then((stop) => stop());
  };
}

export function useNeedsAnswer(): Waiting {
  return useSyncExternalStore(subscribe, () => waiting, () => waiting);
}

export function notOnXLine(count: number): string {
  return `${count === 1 ? "1 post" : `${count} posts`} did not go out`;
}

export function answerTitle(item: Pick<NeedsAnswer, "kind" | "handle">): string {
  if (item.kind === "post") return "Own post";
  return `${item.kind === "quote" ? "Quote of" : "Reply to"} @${item.handle ?? ""}`;
}
