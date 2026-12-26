import { useState } from "react";
import { NotRead, ReadFailure } from "../../components/ReadFailure";
import { SaveForm } from "../../components/SaveForm";
import { btn, danger, Disclosure, field, muted, Notice, panel, panelTitle } from "../../components/ui";
import { api } from "../../lib/api";
import { browserNotices } from "../../lib/browserNotices";
import { errorText } from "../../lib/errors";
import { scoutRunsInBackground } from "../../lib/scoutVisible";
import type { BrowserInfo } from "../../lib/types";
import { unsaved, useUnsaved } from "../../lib/unsaved";
import { useBrowser } from "../../lib/useBrowser";
import { useLoaded, type Loaded } from "../../lib/useLoaded";

export function ScoutVisibleToggle({ checked, onChange, disabled }: { checked: boolean; onChange: (visible: boolean) => void; disabled?: boolean }) {
  return (
    <label className="flex items-start gap-2.5 text-sm">
      <input type="checkbox" className="mt-0.5" aria-label="Scout in the visible window" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      <span>
        <span className="font-medium">Scout in the visible window</span>
        <span className={`block ${muted}`}>
          {scoutRunsInBackground(checked)
            ? "Off keeps Scout reading in the background (default). Turn on only when you want Scout to scroll in the managed X window."
            : "On scrolls Scout in the managed X window. Turn off to return to background Scout."}
        </span>
      </span>
    </label>
  );
}

const typedPath = unsaved<string>();

export function DifferentBrowser({ info, browser }: { info: BrowserInfo; browser: Loaded<BrowserInfo> }) {
  const typed = useUnsaved(typedPath);
  const path = typed ?? info.override_path ?? "";
  const save = async () => {
    const override_path = path.trim() || null;
    await api.setBrowserPath(override_path);
    browser.put({ ...info, override_path });
    typedPath.settle(typed);
    await browser.reload();
  };
  return (
    <Disclosure summary="Use a different browser">
      <SaveForm label="Save path" onSave={save} isChanged={typed !== null}>
        <p className={`text-sm ${muted}`}>The app uses Google Chrome with its own profile. Your own Chrome profile stays separate. Chrome for Testing does not work, because X detects it.</p>
        {info.install && (
          <p className={`text-xs ${muted}`}>
            In use: <code>{info.install.path}</code>
          </p>
        )}
        {info.profile_dir && (
          <p className={`text-xs ${muted}`}>
            Profile: <code>{info.profile_dir}</code>
          </p>
        )}
        <input aria-label="Browser path override" className={field} placeholder="Leave empty to use Google Chrome" value={path} onChange={(e) => typedPath.write(e.target.value)} />
      </SaveForm>
    </Disclosure>
  );
}

const loadVisible = () => api.getScoutVisibleBrowser();

export function BrowserPanel({ rulesAcknowledged }: { rulesAcknowledged: boolean }) {
  const browser = useBrowser();
  const visible = useLoaded(loadVisible);
  const [isBusy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const info = browser.value;

  const run = async (work: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
      await Promise.all([browser.reload(), visible.reload()]);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className={panel} aria-labelledby="br-h">
      <h2 id="br-h" className={panelTitle}>
        X window
      </h2>
      <div className="mt-3 space-y-4">
        {!info && <NotRead what="the state of the X window" {...browser} rows={1} />}
        {info && (
          <>
            {browserNotices(info).map(({ id, text }) => (
              <Notice key={id} tone="warn">
                {text}
              </Notice>
            ))}
            {visible.value !== null && <ScoutVisibleToggle checked={visible.value} disabled={isBusy} onChange={(next) => void run(() => api.setScoutVisibleBrowser(next))} />}
            {visible.error && <ReadFailure what="the setting of the Scout window" error={visible.error} reload={visible.reload} />}
            <div className="flex flex-wrap gap-2">
              <button type="button" className={btn} disabled={isBusy || info.running || !info.install || !rulesAcknowledged} onClick={() => void run(() => api.launchX())}>
                Open the X window
              </button>
              <button type="button" className={btn} disabled={isBusy || !info.running} onClick={() => void run(() => api.closeX())}>
                Close the X window
              </button>
            </div>
            {!rulesAcknowledged && <p className={`text-sm ${muted}`}>Confirm the rules to open the X window.</p>}
            {error && (
              <p role="alert" className={`text-sm ${danger}`}>
                {error}
              </p>
            )}
            <DifferentBrowser info={info} browser={browser} />
          </>
        )}
      </div>
    </section>
  );
}
