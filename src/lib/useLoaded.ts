import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "./api";
import { errorText } from "./errors";

export interface Loaded<T> {
  value: T | null;
  error: string | null;
  reload: () => Promise<void>;
  put: (value: T) => void;
}

const NO_EVENTS: readonly string[] = [];
export const WINDOW_FOCUS = "window:focus";
const TIMER = "timer:";
export const EACH_2_SECONDS = `${TIMER}2000`;
export const EACH_30_SECONDS = `${TIMER}30000`;

async function subscribe(name: string, handler: () => void): Promise<() => void> {
  if (name.startsWith(TIMER)) {
    const timer = setInterval(handler, Number(name.slice(TIMER.length)));
    return () => clearInterval(timer);
  }
  if (name !== WINDOW_FOCUS) return listen(name, handler);
  window.addEventListener("focus", handler);
  return () => window.removeEventListener("focus", handler);
}

export function useLoaded<T>(load: () => Promise<T>, events: readonly string[] = NO_EVENTS): Loaded<T> {
  const [state, setState] = useState<{ value: T | null; error: string | null }>({ value: null, error: null });
  const turn = useRef(0);

  const reload = useCallback(async () => {
    const mine = ++turn.current;
    try {
      const value = await load();
      if (mine === turn.current) setState({ value, error: null });
    } catch (e) {
      if (mine === turn.current) setState((old) => ({ value: old.value, error: errorText(e) }));
    }
  }, [load]);

  const put = useCallback((value: T) => {
    turn.current++;
    setState({ value, error: null });
  }, []);

  useEffect(() => {
    void reload();
    const listeners = events.map((name) => subscribe(name, () => void reload()));
    return () => listeners.forEach((listener) => void listener.then((stop) => stop()));
  }, [reload, events]);

  return { ...state, reload, put };
}
