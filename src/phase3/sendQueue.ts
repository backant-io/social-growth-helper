import { listen } from "../lib/api";
import { replyInFlight } from "./logic";

let tail: Promise<void> = Promise.resolve();

export function enqueueSend<T>(task: () => Promise<T>): Promise<T> {
  const previous = tail;
  let release: () => void = () => undefined;
  tail = new Promise<void>((resolve) => {
    release = resolve;
  });
  return previous.then(task).finally(() => release());
}

export async function waitUntilDraftSettles(draftId: string, read: () => Promise<{ status: string }>): Promise<void> {
  if (!replyInFlight((await read()).status)) return;
  await new Promise<void>((resolve, reject) => {
    let stop: (() => void) | undefined;
    const done = (next: () => void) => {
      stop?.();
      next();
    };
    const check = () => {
      void read()
        .then((draft) => {
          if (!replyInFlight(draft.status)) done(resolve);
        })
        .catch((error: unknown) => done(() => reject(error)));
    };
    void listen<{ draft_id: string }>("publish:update", (payload) => {
      if (payload.draft_id === draftId) check();
    })
      .then((off) => {
        stop = off;
        check();
      })
      .catch(reject);
  });
}
