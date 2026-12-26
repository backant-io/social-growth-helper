import { useSyncExternalStore } from "react";
import { inTauri, listen } from "./api";
import type { UnknownResult } from "./ogcDraft";

export interface NeedsAnswer {
  draft_id: string;
  kind: "reply" | "quote" | "post";
  handle: string | null;
  post_url: string | null;
  text: string;
  media_paths: string[];
  status: "failed" | "unconfirmed";
  reason: string | null;
  unknown_result: UnknownResult | null;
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

export function notOnXLine(items: Pick<NeedsAnswer, "status">[]): string {
  const failed = items.filter(({ status }) => status === "failed").length;
  const isOne = items.length === 1;
  const posts = isOne ? "1 post" : `${items.length} posts`;
  if (failed === items.length) return `${posts} did not go out`;
  if (failed === 0) return `${posts} ${isOne ? "is" : "are"} not confirmed`;
  return `${posts} did not go out or are not confirmed`;
}

export function answerTitle(item: Pick<NeedsAnswer, "kind" | "handle">): string {
  if (item.kind === "post") return "Own post";
  return `${item.kind === "quote" ? "Quote of" : "Reply to"} @${item.handle ?? ""}`;
}
