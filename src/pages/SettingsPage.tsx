import { Fragment, useState } from "react";
import { NotRead, ReadFailure } from "../components/ReadFailure";
import { btn, btnGhost, btnPrimary, Disclosure, muted, Page, panel, PageHeader, panelTitle, Tabs } from "../components/ui";
import { DataPanel } from "../learning/DataPanel";
import { api } from "../lib/api";
import { errorText } from "../lib/errors";
import type { Go, SettingsTab } from "../lib/place";
import type { LayoutStatus, RulesStatus } from "../lib/types";
import { checkForAppUpdate, installAppUpdate, type UpdateStatus } from "../lib/updater";
import { useLoaded } from "../lib/useLoaded";
import { PreferencesPanel } from "../onboarding/PreferencesStep";
import { Checklist } from "../phase3/Checklist";
import { PublishSettings } from "../phase3/PublishSettings";
import { loadModels, ModelsPanel } from "./ModelsPanel";
import { ActivityPanel } from "./settings/ActivityPanel";
import { BrowserPanel } from "./settings/BrowserPanel";
import { PromptsPanel } from "./settings/PromptsPanel";
import { SecurityPanel } from "./settings/SecurityPanel";
import { UsagePanel } from "./settings/UsagePanel";
import { WritingSettings } from "./settings/WritingSettings";

interface Props {
  tab: SettingsTab;
  go: Go;
  rules: RulesStatus | null;
  offline: boolean;
  onReplayTour: () => void;
  onReadRules: () => void;
  onResumeSetup?: () => void;
  onDataChanged: () => void;
}

const TABS: Array<{ id: SettingsTab; label: string }> = [
  { id: "general", label: "General" },
  { id: "models", label: "AI models" },
  { id: "activity", label: "Activity" },
  { id: "advanced", label: "Advanced" },
];

function UpdatesPanel() {
  const [status, setStatus] = useState<UpdateStatus>({ kind: "idle" });
  const [busy, setBusy] = useState(false);

  const runCheck = async () => {
    setBusy(true);
    setStatus({ kind: "checking" });
    setStatus(await checkForAppUpdate());
    setBusy(false);
  };

  const runInstall = async () => {
    setBusy(true);
    setStatus((s) =>
      s.kind === "available" ? { kind: "downloading", version: s.version } : { kind: "downloading", version: "" },
    );
    setStatus(await installAppUpdate());
    setBusy(false);
  };

  return (
    <section className={panel} aria-labelledby="upd-h">
      <h2 id="upd-h" className={panelTitle}>
        Updates
      </h2>
      <div className="mt-3 flex flex-wrap items-center gap-2">
        <button type="button" className={btn} disabled={busy} onClick={() => void runCheck()}>
          Check for updates
        </button>
        {status.kind === "available" && (
          <button type="button" className={btnPrimary} disabled={busy} onClick={() => void runInstall()}>
            Install {status.version} and restart
          </button>
        )}
      </div>
      <p className={`mt-2 text-sm ${muted}`} role="status">
        {status.kind === "checking" && "Checking…"}
        {status.kind === "up-to-date" && "You are on the latest release."}
        {status.kind === "available" && `Version ${status.version} is ready.`}
        {status.kind === "downloading" && `Downloading ${status.version}…`}
        {status.kind === "ready" && "Update installed. Restarting…"}
        {status.kind === "error" && status.message}
      </p>
    </section>
  );
}

const loadLayout = () => api.windowLayoutStatus();

function LayoutPanel() {
  const layout = useLoaded(loadLayout);
  const [message, setMessage] = useState<string | null>(null);
  const [isBusy, setBusy] = useState(false);

  const run = async (work: () => Promise<LayoutStatus>, done: string) => {
    setBusy(true);
    setMessage(null);
    try {
      await work();
      await layout.reload();
      setMessage(done);
    } catch (e) {
      setMessage(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const status = layout.value;
  const isOff = isBusy || !status?.placement_supported;
  return (
    <section className={panel} aria-labelledby="lay-h">
      <h2 id="lay-h" className={panelTitle}>
        Window layout
      </h2>
      <div className="mt-3 space-y-3">
        {!status && <NotRead what="the window layout" {...layout} rows={1} />}
        {status?.hint && <p className={`text-sm ${muted}`}>{status.hint}</p>}
        {status && (
          <div className="flex flex-wrap gap-2">
            <button type="button" className={btn} disabled={isOff} onClick={() => void run(api.saveWindowLayout, "Layout saved.")}>
              Save this layout
            </button>
            <button type="button" className={btn} disabled={isOff} onClick={() => void run(api.applyWindowLayout, "Layout applied.")}>
              Put the windows side by side
            </button>
            {status.saved && (
              <button type="button" className={btnGhost} disabled={isOff} onClick={() => void run(api.resetWindowLayout, "Saved layout deleted.")}>
                Delete the saved layout
              </button>
            )}
          </div>
        )}
        {message && (
          <p role="status" className={`text-sm ${muted}`}>
            {message}
          </p>
        )}
      </div>
    </section>
  );
}

function DiagnosticsPanel() {
  const [message, setMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const copy = async () => {
    setBusy(true);
    setMessage(null);
    try {
      await navigator.clipboard.writeText(await api.diagnostics());
      setMessage("Diagnostics copied. Tokens and post text are redacted.");
    } catch (e) {
      setMessage((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className={panel} aria-labelledby="diag-h">
      <h2 id="diag-h" className={panelTitle}>
        Diagnostics
      </h2>
      <div className="mt-3">
        <button type="button" className={btn} disabled={busy} onClick={copy}>
          Copy diagnostics
        </button>
      </div>
      {message && (
        <p role="status" className="mt-2 text-sm text-zinc-500">
          {message}
        </p>
      )}
    </section>
  );
}

function ModelsTab({ offline }: { offline: boolean }) {
  const models = useLoaded(loadModels);
  return (
    <div className="space-y-6">
      {models.value && models.error && <ReadFailure what="your AI models" error={models.error} reload={models.reload} />}
      {models.value ? <ModelsPanel {...models.value} offline={offline} onChanged={models.reload} /> : <NotRead what="your AI models" {...models} />}
    </div>
  );
}

const loadAppInfo = () => api.appInfo();

function AppVersion() {
  const { value: info } = useLoaded(loadAppInfo);
  return (
    info && (
      <p className="font-mono text-xs text-zinc-500">
        v{info.version} / {info.platform} {info.arch} / schema {info.schema_version}
      </p>
    )
  );
}

export function SettingsPage({ tab, go, rules, offline, onReplayTour, onReadRules, onResumeSetup, onDataChanged }: Props) {
  const [dataChanges, setDataChanges] = useState(0);
  const readFormsAgain = () => {
    setDataChanges((count) => count + 1);
    onDataChanged();
  };
  return (
    <Page>
      <PageHeader
        title="Settings"
        actions={
          <>
            {onResumeSetup && (
              <button type="button" className={btnPrimary} onClick={onResumeSetup}>
                Finish setup
              </button>
            )}
            <button type="button" className={btnGhost} onClick={onReplayTour}>
              Replay tour
            </button>
            <button type="button" className={btnGhost} onClick={onReadRules}>
              Rules
            </button>
          </>
        }
      />
      <Tabs label="Settings sections" tabs={TABS} active={tab} onChange={(next) => go({ section: "settings", tab: next })} />

      {tab === "general" && (
        <div className="space-y-8">
          <PreferencesPanel />
          <BrowserPanel rulesAcknowledged={rules?.acknowledged ?? false} />
          <UpdatesPanel />
        </div>
      )}

      {tab === "models" && <ModelsTab offline={offline} />}

      {tab === "activity" && <ActivityPanel />}

      {tab === "advanced" && (
        <div className="space-y-8">
          <Fragment key={dataChanges}>
            <UsagePanel />
            <PublishSettings />
            <Disclosure summary="Viral posts, writing and messages">
              <WritingSettings />
            </Disclosure>
            <PromptsPanel />
            <LayoutPanel />
            <SecurityPanel />
            <DiagnosticsPanel />
          </Fragment>
          <DataPanel onDataChanged={readFormsAgain} />
          <Disclosure summary="Live action check">
            <Checklist />
          </Disclosure>
          <AppVersion />
        </div>
      )}
    </Page>
  );
}
