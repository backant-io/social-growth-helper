import { useState, type ReactNode } from "react";
import { NotRead } from "../components/ReadFailure";
import { btnGhost, btnPrimary, danger, field, muted } from "../components/ui";
import { api } from "../lib/api";
import { errorText, useOnlineStatus } from "../lib/errors";
import type { StyleGuide } from "../lib/types";
import { useBrowser } from "../lib/useBrowser";
import { useLoaded } from "../lib/useLoaded";
import { loadModels, ModelsPanel } from "../pages/ModelsPanel";
import { DifferentBrowser } from "../pages/settings/BrowserPanel";
import { useGuideForm } from "../pages/voice/useGuideForm";
import { StepFooter, StepTitle } from "./StepFrame";
import { browserHint, providerHint, SETUP_STEP_COPY, type SetupHint, type SetupKind } from "./tourSteps";

interface StepProps {
  onBack: () => void;
  onNext: () => void;
}

function Frame({ kind, hint, onBack, buttons, children }: { kind: SetupKind; hint?: SetupHint; onBack: () => void; buttons: ReactNode; children?: ReactNode }) {
  const copy = SETUP_STEP_COPY[kind];
  return (
    <div className="flex h-full flex-col">
      <StepTitle>{copy.title}</StepTitle>
      <div className="-mx-1 min-h-0 flex-1 space-y-4 overflow-y-auto p-1">
        <p className={`text-sm ${muted}`}>{copy.intro}</p>
        {hint && (
          <p role="status" data-testid="setup-hint" className={`text-sm ${hint.done ? "text-emerald-600 dark:text-emerald-400" : "text-amber-600 dark:text-amber-400"}`}>
            {hint.text}
          </p>
        )}
        {children}
      </div>
      <StepFooter onBack={onBack}>{buttons}</StepFooter>
    </div>
  );
}

function SkipButton({ onNext }: { onNext: () => void }) {
  return (
    <button type="button" onClick={onNext} className={btnGhost}>
      Skip for now
    </button>
  );
}

function NextButton({ onNext }: { onNext: () => void }) {
  return (
    <button type="button" onClick={onNext} className={btnPrimary}>
      Next
    </button>
  );
}

function Problem({ text }: { text: string }) {
  return (
    <p role="alert" className={`text-sm ${danger}`}>
      {text}
    </p>
  );
}

function BrowserStep({ rulesAcknowledged, onBack, onNext }: StepProps & { rulesAcknowledged: boolean }) {
  const browser = useBrowser();
  const [isBusy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const info = browser.value;
  const open = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.launchX();
      await browser.reload();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const buttons = info?.x_logged_in ? (
    <NextButton onNext={onNext} />
  ) : (
    <>
      <SkipButton onNext={onNext} />
      <button type="button" className={btnPrimary} disabled={isBusy || !info?.install || !rulesAcknowledged} onClick={() => void open()}>
        Open the X window
      </button>
    </>
  );
  return (
    <Frame kind="browser" hint={browser.error ? undefined : browserHint(info, rulesAcknowledged)} onBack={onBack} buttons={buttons}>
      {browser.error && <NotRead what="the state of the X window" {...browser} />}
      {error && !info?.running && <Problem text={error} />}
      {info && <DifferentBrowser info={info} onSaved={browser.reload} />}
    </Frame>
  );
}

function ProvidersStep({ onBack, onNext }: StepProps) {
  const offline = !useOnlineStatus();
  const models = useLoaded(loadModels);
  const hint = models.value ? providerHint(models.value.providers, models.value.routes) : undefined;
  return (
    <Frame kind="providers" hint={hint} onBack={onBack} buttons={hint?.done ? <NextButton onNext={onNext} /> : <SkipButton onNext={onNext} />}>
      {models.value && !models.error ? <ModelsPanel compact {...models.value} offline={offline} onChanged={models.reload} /> : <NotRead what="your AI models" {...models} />}
    </Frame>
  );
}

function StyleForm({ stored, onBack, onNext }: StepProps & { stored: StyleGuide }) {
  const { form, isChanged, change, save } = useGuideForm(stored, "From the setup");
  const [isBusy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const saveAndContinue = async () => {
    setBusy(true);
    setError(null);
    try {
      if (isChanged) await save(async () => undefined);
      onNext();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const buttons = (
    <>
      {!isChanged && <SkipButton onNext={onNext} />}
      <button type="button" className={btnPrimary} disabled={isBusy || !form.free_text_guide.trim()} onClick={() => void saveAndContinue()}>
        Save and continue
      </button>
    </>
  );
  return (
    <Frame kind="style" onBack={onBack} buttons={buttons}>
      <textarea aria-label="How you write" rows={6} className={`${field} py-2`} value={form.free_text_guide} onChange={(e) => change({ free_text_guide: e.target.value })} />
      {error && <Problem text={error} />}
    </Frame>
  );
}

const loadGuide = () => api.styleGetActiveGuide();

function StyleStep({ onBack, onNext }: StepProps) {
  const guide = useLoaded(loadGuide);
  if (guide.value) return <StyleForm stored={guide.value} onBack={onBack} onNext={onNext} />;
  return (
    <Frame kind="style" onBack={onBack} buttons={<SkipButton onNext={onNext} />}>
      <NotRead what="your voice" {...guide} />
    </Frame>
  );
}

export function SetupStep({ kind, rulesAcknowledged, ...step }: StepProps & { kind: SetupKind; rulesAcknowledged: boolean }) {
  switch (kind) {
    case "browser":
      return <BrowserStep rulesAcknowledged={rulesAcknowledged} {...step} />;
    case "providers":
      return <ProvidersStep {...step} />;
    case "style":
      return <StyleStep {...step} />;
  }
}
