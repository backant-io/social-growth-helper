import { api } from "./api";
import type { BrowserInfo } from "./types";
import { EACH_2_SECONDS, useLoaded, type Loaded } from "./useLoaded";

const EVENTS = [EACH_2_SECONDS];

let reading: Promise<BrowserInfo> | null = null;

function readBrowser(): Promise<BrowserInfo> {
  reading ??= api.browserInfo().finally(() => {
    reading = null;
  });
  return reading;
}

export function useBrowser(): Loaded<BrowserInfo> {
  return useLoaded(readBrowser, EVENTS);
}
