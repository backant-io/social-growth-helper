import { useSyncExternalStore } from "react";

export interface RepeatQuestion {
  text: string;
  answer: (postAgain: boolean) => void;
}

const MARK = "[ask:repeat] ";
export const NOT_REPEATED = "Not posted. The same text is already on X.";

let open: RepeatQuestion | null = null;
const readers = new Set<() => void>();

function show(next: RepeatQuestion | null): void {
  open = next;
  readers.forEach((reader) => reader());
}

function ask(text: string): Promise<boolean> {
  open?.answer(false);
  return new Promise((resolve) => {
    show({
      text,
      answer: (postAgain) => {
        show(null);
        resolve(postAgain);
      },
    });
  });
}

export async function askBeforeRepeat<T>(publish: (repeatOk: boolean) => Promise<T>): Promise<T> {
  try {
    return await publish(false);
  } catch (e) {
    const message = e instanceof Error ? e.message : String(e);
    if (!message.startsWith(MARK)) throw e;
    if (!(await ask(message.slice(MARK.length)))) throw new Error(NOT_REPEATED);
    return publish(true);
  }
}

function subscribe(reader: () => void): () => void {
  readers.add(reader);
  return () => readers.delete(reader);
}

export function useRepeatQuestion(): RepeatQuestion | null {
  return useSyncExternalStore(subscribe, () => open, () => open);
}
