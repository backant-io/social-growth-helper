import { useEffect, useState } from "react";
import { OfflineBanner } from "../components/OfflineBanner";
import { btn, btnGhost, btnPrimary } from "../components/ui";
import { api } from "../lib/api";
import { useOnlineStatus } from "../lib/errors";
import type { Go, Place } from "../lib/place";
import { PreferencesStep } from "./PreferencesStep";
import { ReadyStep } from "./ReadyStep";
import { RulesStep } from "./RulesStep";
import { keepSetupStep, setupStep } from "./setupSkip";
import { SetupStep } from "./SetupSteps";
import { Spotlight } from "./Spotlight";
import { TOUR_STEPS, wizardOrder, type WizardStep } from "./tourSteps";

export type OnboardingMode = "full" | "tour" | "rules" | "setup";

interface Props {
  mode: OnboardingMode;
  rulesAcknowledged: boolean;
  onFinished: (next: Place) => void;
  onRulesAcknowledged: () => Promise<void>;
  onDismiss: () => void;
  /** Leaves setup unfinished and opens the app. Shown on every first-run and resume screen. */
  onSkip?: () => void;
  onNavigate: Go;
}

function Welcome({ onStart, onSkip }: { onStart: () => void; onSkip?: () => void }) {
  return (
    <div className="atmosphere fixed inset-0 z-40 flex items-center justify-center p-6" role="dialog" aria-modal="true" aria-label="Welcome">
      <div className="w-full max-w-xl">
        <span className="eyebrow">Social Growth Helper</span>
        <h1 className="mt-3 text-[2.75rem] leading-[1.05] font-semibold tracking-tight">Grow on X in your own voice.</h1>
        <p className="mt-4 max-w-md text-[0.95rem] leading-relaxed text-zinc-600 dark:text-zinc-400">
          The app finds posts to reply to and helps you write. You read, you decide, you click.
        </p>
        <div className="mt-8 flex flex-wrap items-center gap-3">
          <button type="button" onClick={onStart} className={`${btnPrimary} px-5 py-2.5`} autoFocus>
            Take the 1 minute tour
          </button>
          {onSkip && (
            <button type="button" onClick={onSkip} className={`${btn} px-5 py-2.5`} data-testid="skip-setup">
              Skip setup and explore
            </button>
          )}
        </div>
        <p className="mt-4 text-sm text-zinc-500">Without the setup, the app does nothing on X. You can finish it later on the page Today.</p>
      </div>
    </div>
  );
}

function firstOpenStep(steps: WizardStep[]): number {
  const stopped = steps.findIndex(({ kind }) => kind === setupStep());
  return Math.max(stopped, steps.findIndex(({ kind }) => kind === "preferences"));
}

export function Onboarding({ mode, rulesAcknowledged, onFinished, onRulesAcknowledged, onDismiss, onSkip, onNavigate }: Props) {
  const [steps] = useState(() => {
    if (mode === "rules") return [{ kind: "rules" as const }];
    if (mode === "tour") return wizardOrder().filter((s) => s.kind === "tour");
    if (mode === "setup") return wizardOrder().filter((s) => s.kind !== "tour");
    return wizardOrder(rulesAcknowledged);
  });
  const [welcomed, setWelcomed] = useState(mode !== "full");
  const [index, setIndex] = useState(() => (mode === "setup" && rulesAcknowledged ? firstOpenStep(steps) : 0));
  const online = useOnlineStatus();
  const step = steps[index];
  const wizard = mode === "full" || mode === "setup";
  const moveTo = (to: number) => {
    const next = Math.min(steps.length - 1, Math.max(0, to));
    if (wizard) keepSetupStep(steps[next].kind);
    setIndex(next);
  };
  const back = () => moveTo(index - 1);
  const next = () => moveTo(index + 1);
  const tourStep = step.kind === "tour" ? TOUR_STEPS[step.tourIndex] : null;

  useEffect(() => {
    if (welcomed && tourStep) onNavigate(tourStep.place);
  }, [welcomed, tourStep, onNavigate]);

  const finishSetup = async (to: Place) => {
    await api.completeTour();
    onFinished(to);
  };
  const isLast = index === steps.length - 1;
  const tourCount = steps.filter((s) => s.kind === "tour").length;

  if (!welcomed) return <Welcome onStart={() => setWelcomed(true)} onSkip={onSkip} />;

  if (tourStep) {
    return (
      <Spotlight
        target={tourStep.target}
        title={tourStep.title}
        body={tourStep.body}
        index={index}
        total={tourCount}
        onBack={back}
        onNext={mode === "tour" && isLast ? onDismiss : next}
        onSkip={mode === "tour" ? onDismiss : onSkip}
        skipLabel={mode === "tour" ? "Close" : "Skip setup"}
        nextLabel={mode === "tour" && isLast ? "Done" : index === tourCount - 1 ? "Continue to setup" : undefined}
      />
    );
  }

  return (
    <div className="atmosphere fixed inset-0 z-40 flex items-center justify-center p-6" role="dialog" aria-modal="true" aria-label="Welcome">
      <div className="flex h-[min(660px,92vh)] w-full max-w-2xl flex-col">
        <div className="mb-5 flex shrink-0 items-center justify-between">
          <div className="eyebrow">
            {wizard ? `Setup, step ${index - tourCount + 1} of ${steps.length - tourCount}` : "Rules"}
          </div>
          <div className="flex items-center gap-1">
            {wizard && onSkip && (
              <button type="button" onClick={onSkip} className={btnGhost} data-testid="skip-setup">
                Skip setup
              </button>
            )}
            {!wizard && (
              <button type="button" onClick={onDismiss} className={btnGhost}>
                Close
              </button>
            )}
          </div>
        </div>
        {wizard && !online && (
          <div className="mb-4">
            <OfflineBanner offline text="You are offline. You can connect X and an AI when the internet is back." />
          </div>
        )}
        <div className="min-h-0 flex-1">
          {step.kind === "preferences" && (
            <div className="flex h-full flex-col">
              <h2 className="mb-3 text-[1.75rem] leading-tight font-semibold">What do you write about?</h2>
              <div className="min-h-0 flex-1">
                <PreferencesStep onBack={back} onSaved={next} />
              </div>
            </div>
          )}
          {(step.kind === "browser" || step.kind === "providers" || step.kind === "style") && (
            <SetupStep key={step.kind} kind={step.kind} rulesAcknowledged={rulesAcknowledged} onBack={back} onNext={next} />
          )}
          {step.kind === "ready" && <ReadyStep onBack={back} onFinish={finishSetup} />}
          {step.kind === "rules" && (
            <RulesStep
              alreadyAcknowledged={rulesAcknowledged}
              onBack={wizard && index > 0 ? back : undefined}
              onClose={wizard ? next : onDismiss}
              closeLabel={wizard ? "Continue" : "Close"}
              onAcknowledged={async () => {
                await onRulesAcknowledged();
                if (wizard) next();
              }}
            />
          )}
        </div>
      </div>
    </div>
  );
}
