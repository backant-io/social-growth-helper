import { useState, type ReactNode } from "react";
import { routeIsSet } from "../components/modelRoute";
import { NotRead } from "../components/ReadFailure";
import { btn, btnPrimary, danger, list, muted } from "../components/ui";
import { api } from "../lib/api";
import { X_WINDOW_OPEN } from "../lib/browserNotices";
import { errorText } from "../lib/errors";
import type { Place } from "../lib/place";
import type { BrowserInfo } from "../lib/types";
import { useSetupBrowser } from "../lib/useBrowser";
import { useLoaded, WINDOW_FOCUS } from "../lib/useLoaded";
import { p3 } from "../phase3/api";
import { firstSession } from "../phase3/logic";
import { StepFooter, StepTitle } from "./StepFrame";

const EVENTS = [WINDOW_FOCUS];

async function loadPlan() {
  const [routes, preferences] = await Promise.all([api.llmListTaskRoutes(), api.getPreferences()]);
  return { hasModel: routeIsSet(routes.find((route) => route.task_type === "reply_drafting")), topics: preferences.niche_topics };
}

function signInDetail({ install, running, x_logged_in }: BrowserInfo): string {
  if (!install) return "Install Google Chrome first.";
  return running && !x_logged_in ? X_WINDOW_OPEN : "One time, in the X window of this app.";
}

function CheckRow({ isDone, title, detail, children }: { isDone: boolean; title: string; detail: string; children?: ReactNode }) {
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
  const browser = useSetupBrowser();
  const plan = useLoaded(loadPlan, EVENTS);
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
  const openX = () =>
    void run(async () => {
      await api.launchX();
      await browser.reload();
    });
  const info = browser.value;
  const isRead = info !== null && plan.value !== null;
  const isSignedIn = info?.x_logged_in ?? false;
  const hasModel = plan.value?.hasModel ?? false;
  const isReady = isSignedIn && hasModel;
  const start = () =>
    void run(async () => {
      await p3.scoutStart(firstSession(plan.value?.topics ?? []));
      await onFinish({ section: "scout", setup: false });
    });

  return (
    <div className="flex h-full flex-col">
      <StepTitle>{isReady ? "Ready for your first session" : "Almost ready"}</StepTitle>
      {!isRead && (
        <NotRead
          what="the state of your setup"
          error={browser.error ?? plan.error}
          reload={async () => {
            await Promise.all([browser.reload(), plan.reload()]);
          }}
        />
      )}
      {isRead && (
        <>
          <p className={`text-sm ${muted}`}>{isReady ? "Scout reads X now and finds the first posts for you." : "Scout needs these two things. The page Today shows them until they are done."}</p>
          <ul className={`mt-5 ${list}`}>
            <CheckRow isDone={isSignedIn} title={isSignedIn ? "Signed in to X" : "Sign in to X"} detail={signInDetail(info)}>
              <button type="button" className={btn} disabled={isBusy || !info.install} onClick={openX}>
                Open the X window
              </button>
            </CheckRow>
            <CheckRow isDone={hasModel} title={hasModel ? "AI connected" : "Connect an AI"} detail="It drafts your replies and posts.">
              <button type="button" className={btn} disabled={isBusy} onClick={() => void onFinish({ section: "settings", tab: "models" })}>
                Connect
              </button>
            </CheckRow>
          </ul>
        </>
      )}
      {error && (
        <p role="alert" className={`mt-4 text-sm ${danger}`}>
          {error}
        </p>
      )}
      <div className="mt-auto">
        <StepFooter onBack={onBack}>
          {isReady ? (
            <button type="button" className={btnPrimary} disabled={isBusy} onClick={start}>
              {isBusy ? "Starting…" : "Start the first Scout session"}
            </button>
          ) : (
            <button type="button" className={btnPrimary} onClick={() => void run(() => onFinish({ section: "today" }))}>
              Go to Today
            </button>
          )}
        </StepFooter>
      </div>
    </div>
  );
}
