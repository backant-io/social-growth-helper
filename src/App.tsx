import { useCallback, useEffect, useRef, useState } from "react";
import { BrowserStateBanner } from "./components/BrowserStateBanner";
import { LockedPage } from "./components/LockedPage";
import { NeedsAnswerStrip } from "./components/NeedsAnswerStrip";
import { OfflineBanner } from "./components/OfflineBanner";
import { QuitGuardModal } from "./components/QuitGuardModal";
import { RepeatQuestionModal } from "./components/RepeatQuestionModal";
import { SECTIONS } from "./components/sections";
import { Sidebar } from "./components/Sidebar";
import { btn } from "./components/ui";
import { learningApi } from "./learning/api";
import { api, listen } from "./lib/api";
import { useOnlineStatus } from "./lib/errors";
import { inboxApi } from "./lib/inboxApi";
import { refreshNeedsAnswer } from "./lib/needsAnswer";
import { homeOf, placeFromEvent, type Go, type Place } from "./lib/place";
import type { OnboardingStatus, QuitGuardPayload } from "./lib/types";
import { checkForAppUpdate, installAppUpdate } from "./lib/updater";
import { useLoaded } from "./lib/useLoaded";
import { Onboarding, type OnboardingMode } from "./onboarding/Onboarding";
import { clearSetupSkipped, isLocked, isSetupSkipped, markSetupSkipped } from "./onboarding/setupSkip";
import { AnalyticsSection } from "./pages/analytics/AnalyticsSection";
import { DiscoverPage } from "./pages/discover/DiscoverPage";
import { InboxPage } from "./pages/inbox/InboxPage";
import { SettingsPage } from "./pages/SettingsPage";
import { TodayPage } from "./pages/today/TodayPage";
import { VoicePage } from "./pages/voice/VoicePage";
import { WritePage } from "./pages/write/WritePage";
import { p3 } from "./phase3/api";
import { CommandPalette, ShortcutHelp } from "./phase3/CommandPalette";
import { APP_COMMANDS, isDialogOpen, matchShortcut, sectionShortcut } from "./phase3/logic";
import { ScoutPage } from "./phase3/ScoutPage";

const INBOX_EVENTS = ["publish:update", "growth:first_hour", "inbox:updated"];
const loadWaiting = () => inboxApi().list().then((items) => items.filter((item) => item.status === "waiting").length);

function UpdateStrip({ version }: { version: string }) {
  const [isBusy, setBusy] = useState(false);
  return (
    <div role="status" className="flex flex-wrap items-center justify-between gap-3 border-b border-zinc-200 bg-zinc-50 px-10 py-2 text-sm dark:border-zinc-800 dark:bg-zinc-900">
      <span>Version {version} is ready.</span>
      <button
        type="button"
        className={btn}
        disabled={isBusy}
        onClick={() => {
          setBusy(true);
          void installAppUpdate().finally(() => setBusy(false));
        }}
      >
        {isBusy ? "Installing…" : "Install and restart"}
      </button>
    </div>
  );
}

export default function App() {
  const [place, setPlace] = useState<Place>(homeOf("today"));
  const [status, setStatus] = useState<OnboardingStatus | null>(null);
  const [overlay, setOverlay] = useState<OnboardingMode | null>(null);
  const [skipped, setSkipped] = useState(isSetupSkipped);
  const returnTo = useRef<Place | null>(null);
  const placeRef = useRef(place);
  placeRef.current = place;
  const [quitJobs, setQuitJobs] = useState<string[] | null>(null);
  const online = useOnlineStatus();
  const [suggestions, setSuggestions] = useState(0);
  const [palette, setPalette] = useState(false);
  const [help, setHelp] = useState(false);
  const [updateVersion, setUpdateVersion] = useState<string | null>(null);
  const waiting = useLoaded(loadWaiting, INBOX_EVENTS);
  const { reload: reloadWaiting } = waiting;
  const countWaiting = useCallback(() => void reloadWaiting(), [reloadWaiting]);
  const main = useRef<HTMLElement>(null);

  const go = useCallback<Go>((next) => {
    setPlace(next);
    main.current?.scrollTo?.({ top: 0 });
  }, []);

  const refresh = useCallback(async () => {
    setStatus(await api.onboardingStatus());
  }, []);

  useEffect(() => {
    void p3
      .killSwitch()
      .then((on) => (on ? p3.setKillSwitch(false) : undefined))
      .catch(() => undefined);
    void refresh();
    void checkForAppUpdate().then((s) => {
      if (s.kind === "available") setUpdateVersion(s.version);
    });
  }, [refresh]);

  const acknowledged = status?.rules.acknowledged ?? false;
  useEffect(() => {
    if (!acknowledged) return;
    learningApi
      .reflectIfDue()
      .catch(() => null)
      .then(() => learningApi.proposedCount())
      .then(setSuggestions)
      .catch(() => undefined);
  }, [acknowledged]);

  useEffect(() => {
    if (acknowledged && skipped) {
      clearSetupSkipped();
      setSkipped(false);
    }
  }, [acknowledged, skipped]);

  useEffect(() => {
    if (!status || overlay || skipped) return;
    if (!status.tour_completed) setOverlay("full");
    // Re-prompt for the rules only when the notice version changed.
    else if (!status.rules.acknowledged) setOverlay("rules");
  }, [status, overlay, skipped]);

  const closeOverlay = () => {
    setOverlay(null);
    if (returnTo.current) setPlace(returnTo.current);
    returnTo.current = null;
  };

  const openTour = () => {
    returnTo.current = placeRef.current;
    setOverlay("tour");
  };

  const skipSetup = async () => {
    markSetupSkipped();
    setSkipped(true);
    returnTo.current = null;
    setOverlay(null);
    go(homeOf("today"));
    await api.completeTour().catch(() => undefined);
    await refresh();
  };

  const resumeSetup = () => {
    clearSetupSkipped();
    setSkipped(false);
    setOverlay("setup");
  };

  useEffect(() => {
    const offs: Array<Promise<() => void>> = [
      listen<string>("menu-action", (a) => {
        if (a === "replay_tour") openTour();
        if (a === "read_rules") setOverlay("rules");
      }),
      listen<QuitGuardPayload>("quit-guard", (p) => {
        if (p.kind === "needs_confirmation") setQuitJobs(p.jobs);
      }),
      listen<string>("nav:go", (name) => go(placeFromEvent(name))),
    ];
    return () => {
      offs.forEach((p) => p.then((off) => off()));
    };
  }, [go]);

  useEffect(() => {
    if (overlay) return;
    const onKey = (e: KeyboardEvent) => {
      const a = matchShortcut(e);
      const section = isDialogOpen() ? null : sectionShortcut(e);
      if (section) go(homeOf(section));
      else if (a === "palette") setPalette((v) => !v);
      else if (a === "help") setHelp(true);
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [go, overlay]);

  const runCommand = (id: string) => {
    const command = APP_COMMANDS.find((other) => other.id === id);
    if (command?.place) go(command.place);
    else if (id === "help") setHelp(true);
    else if (id === "tour") openTour();
  };

  const locked = status ? isLocked(status.rules.acknowledged, skipped) : false;
  const isSetupOpen = !!status && !status.rules.acknowledged && skipped && !overlay;

  const page = () => {
    if (locked && place.section !== "settings") {
      return <LockedPage title={SECTIONS.find((s) => s.id === place.section)?.label ?? ""} onReviewRules={() => setOverlay("rules")} />;
    }
    switch (place.section) {
      case "today":
        return <TodayPage go={go} isSetupOpen={isSetupOpen} onSetup={resumeSetup} />;
      case "scout":
        return <ScoutPage key={String(place.setup)} startOpen={place.setup} go={go} />;
      case "write":
        return <WritePage tab={place.tab} go={go} />;
      case "inbox":
        return <InboxPage tab={place.tab} go={go} onChanged={countWaiting} />;
      case "discover":
        return <DiscoverPage tab={place.tab} go={go} />;
      case "analytics":
        return <AnalyticsSection tab={place.tab} go={go} />;
      case "voice":
        return <VoicePage tab={place.tab} go={go} suggestions={suggestions} onSuggestions={setSuggestions} />;
      case "settings":
        return (
          <SettingsPage
            tab={place.tab}
            go={go}
            onResumeSetup={isSetupOpen ? resumeSetup : undefined}
            rules={status?.rules ?? null}
            offline={!online}
            onReplayTour={openTour}
            onReadRules={() => setOverlay("rules")}
            onDataChanged={() => {
              void refresh();
              void reloadWaiting();
              void refreshNeedsAnswer();
              void learningApi.proposedCount().then(setSuggestions, () => setSuggestions(0));
            }}
          />
        );
    }
  };

  return (
    <>
      <div className="flex h-full" inert={overlay !== null}>
        <Sidebar active={place.section} go={go} locked={locked} badges={{ inbox: waiting.value ?? 0, voice: suggestions }} />
        <div className="atmosphere flex min-w-0 flex-1 flex-col">
          <BrowserStateBanner />
          <NeedsAnswerStrip />
          {updateVersion && <UpdateStrip version={updateVersion} />}
          <main ref={main} data-tour="main" className="min-w-0 flex-1 overflow-y-auto px-10 py-9">
            <OfflineBanner offline={!online} />
            {page()}
          </main>
        </div>
      </div>
      {palette && <CommandPalette commands={APP_COMMANDS} onRun={runCommand} onClose={() => setPalette(false)} />}
      <RepeatQuestionModal />
      {help && <ShortcutHelp onClose={() => setHelp(false)} />}
      {overlay && status && (
        <Onboarding
          mode={overlay}
          rulesAcknowledged={status.rules.acknowledged}
          onRulesAcknowledged={() => refresh()}
          onDismiss={overlay === "full" || overlay === "setup" ? undefined : closeOverlay}
          onSkip={overlay === "full" || overlay === "setup" ? () => void skipSetup() : undefined}
          onNavigate={go}
          onFinished={async (next) => {
            clearSetupSkipped();
            setSkipped(false);
            await refresh();
            closeOverlay();
            if (next) go(next);
          }}
        />
      )}
      {quitJobs && <QuitGuardModal jobs={quitJobs} onCancel={() => setQuitJobs(null)} onQuit={() => void api.quitApp()} />}
    </>
  );
}
