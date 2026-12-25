import { useState } from "react";
import { routeIsSet } from "../components/modelRoute";
import { btn, btnGhost, btnPrimary, danger, list, LoadingBlock, muted } from "../components/ui";
import { api } from "../lib/api";
import { errorText } from "../lib/errors";
import type { Place } from "../lib/place";
import { useLoaded, WINDOW_FOCUS } from "../lib/useLoaded";
import { p3 } from "../phase3/api";
import { firstSession } from "../phase3/logic";

const EVENTS = [WINDOW_FOCUS];

async function loadReadiness() {
  const [browser, routes, preferences] = await Promise.all([api.browserInfo(), api.llmListTaskRoutes(), api.getPreferences()]);
  return {
    hasChrome: browser.install !== null,
    isSignedIn: browser.x_logged_in,
    hasModel: routeIsSet(routes.find((route) => route.task_type === "reply_drafting")),
    topics: preferences.niche_topics,
  };
}

function CheckRow({ isDone, title, detail, children }: { isDone: boolean; title: string; detail: string; children?: React.ReactNode }) {
  return (
    <li className="flex items-center justify-between gap-4 py-3.5">
      <div className="flex gap-3">
        <span aria-hidden="true" className="w-4 text-center">
          {isDone ? "✓" : "–"}
        </span>
        <div>
          <p className="text-[15px] font-medium">{title}</p>
          <p className={`text-sm ${muted}`}>{detail}</p>
        </div>
      </div>
      {!isDone && children}
    </li>
  );
}

export function ReadyStep({ onBack, onFinish }: { onBack: () => void; onFinish: (next: Place) => Promise<void> }) {
  const readiness = useLoaded(loadReadiness, EVENTS);
  const [isBusy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const run = async (work: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const state = readiness.value;
  if (!state) return readiness.error ? <p className={`text-sm ${danger}`}>{readiness.error}</p> : <LoadingBlock label="Checking the setup" />;
  const isReady = state.isSignedIn && state.hasModel;
  const start = () =>
    void run(async () => {
      await p3.scoutStart(firstSession(state.topics));
      await onFinish({ section: "scout", setup: false });
    });

  return (
    <div className="flex h-full flex-col">
      <h2 className="mb-2 text-[1.75rem] leading-tight font-semibold">{isReady ? "Ready for your first session" : "Almost ready"}</h2>
      <p className={`text-sm ${muted}`}>{isReady ? "Scout reads X now and finds the first posts for you." : "Scout needs these two things. The page Today shows them until they are done."}</p>
      <ul className={`mt-5 ${list}`}>
        <CheckRow isDone={state.isSignedIn} title={state.isSignedIn ? "Signed in to X" : "Sign in to X"} detail={state.hasChrome ? "One time, in the X window of this app." : "Install Google Chrome first."}>
          <button type="button" className={btn} disabled={isBusy || !state.hasChrome} onClick={() => void run(() => api.launchX())}>
            Open the X window
          </button>
        </CheckRow>
        <CheckRow isDone={state.hasModel} title={state.hasModel ? "AI connected" : "Connect an AI"} detail="It drafts your replies and posts.">
          <button type="button" className={btn} disabled={isBusy} onClick={() => void onFinish({ section: "settings", tab: "models" })}>
            Connect
          </button>
        </CheckRow>
      </ul>
      {error && (
        <p role="alert" className={`mt-4 text-sm ${danger}`}>
          {error}
        </p>
      )}
      <div className="mt-auto flex justify-between border-t border-zinc-200 pt-4 dark:border-zinc-800">
        <button type="button" onClick={onBack} className={btnGhost}>
          Back
        </button>
        {isReady ? (
          <button type="button" className={btnPrimary} disabled={isBusy} onClick={start}>
            {isBusy ? "Starting…" : "Start the first Scout session"}
          </button>
        ) : (
          <button type="button" className={btnPrimary} onClick={() => void onFinish({ section: "today" })}>
            Go to Today
          </button>
        )}
      </div>
    </div>
  );
}
