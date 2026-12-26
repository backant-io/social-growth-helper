import { useCallback, useEffect, useState } from "react";
import { api, listen } from "../lib/api";
import { bannerFor, sameStatus, type BannerAction, type BrowserStatus } from "../lib/browserState";
import { errorText } from "../lib/errors";
import { ActionNotice, btn } from "./ui";

const POLL_MS = 5000;

/** Persistent X state: logged out, challenge, suspended, locked, closed unexpectedly (BRW-06, BRW-08, BRW-11). */
export function BrowserStateBanner() {
  const [status, setStatus] = useState<BrowserStatus | null>(null);
  const [busy, setBusy] = useState<BannerAction | null>(null);
  const [error, setError] = useState<string | null>(null);

  const update = useCallback((next: BrowserStatus | null) => setStatus((cur) => (sameStatus(cur, next) ? cur : next)), []);
  const refresh = useCallback(() => {
    api.browserStatus().then(update).catch(() => undefined);
  }, [update]);

  useEffect(() => {
    refresh();
    const timer = window.setInterval(refresh, POLL_MS);
    const off = listen("browser:halt", refresh);
    return () => {
      window.clearInterval(timer);
      void off.then((f) => f());
    };
  }, [refresh]);

  const banner = bannerFor(status);
  if (!banner) return null;

  const run = async (action: BannerAction) => {
    setBusy(action);
    setError(null);
    try {
      if (action === "focus") await api.focusX();
      else if (action === "resume") update(await api.resumeBrowser());
      else if (action === "abort") update(await api.abortBrowserJob());
      else {
        await api.launchX();
        refresh();
      }
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  };

  const label: Record<BannerAction, string> = { focus: "Show X window", resume: banner.resumeLabel, abort: "Abort", relaunch: "Relaunch X" };

  return (
    <ActionNotice
      tone={banner.tone}
      action={banner.actions.map((a) => (
        <button key={a} type="button" className={btn} disabled={busy !== null} onClick={() => void run(a)}>
          {label[a]}
        </button>
      ))}
    >
      <strong className="font-medium">{banner.title}.</strong> {error ?? banner.body}
    </ActionNotice>
  );
}
