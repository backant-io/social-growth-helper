import { useState } from "react";
import { api } from "./api";
import type { BrowserInfo } from "./types";
import { EACH_2_SECONDS, useLoaded, WINDOW_FOCUS, type Loaded } from "./useLoaded";

const WHEN_THE_USER_COMES_BACK = [WINDOW_FOCUS];
const ALL_THE_TIME = [WINDOW_FOCUS, EACH_2_SECONDS];

let reading: Promise<BrowserInfo> | null = null;

function readBrowser(): Promise<BrowserInfo> {
  reading ??= api.browserInfo().finally(() => {
    reading = null;
  });
  return reading;
}

export function useSetupBrowser(): Loaded<BrowserInfo> {
  return useLoaded(readBrowser, ALL_THE_TIME);
}

export function useBrowser(): Loaded<BrowserInfo> {
  const [isSigningIn, setSigningIn] = useState(false);
  const browser = useLoaded(readBrowser, isSigningIn ? ALL_THE_TIME : WHEN_THE_USER_COMES_BACK);
  const waitsForLogin = browser.value !== null && browser.value.running && !browser.value.x_logged_in;
  if (waitsForLogin !== isSigningIn) setSigningIn(waitsForLogin);
  return browser;
}
