import { useState } from "react";
import { Modal } from "../components/ui";
import { forgetUnsaved } from "../lib/unsaved";
import { forgetCompose, keepTextAfterImport } from "../pages/write/compose";
import { forgetAllReplies } from "../phase3/replies";
import { learningApi } from "./api";
import { canConfirmWipe, formatBytes, WIPE_CONFIRMATION } from "./model";
import type { ExportSummary, ImportSummary, Manifest } from "./types";
import { btn, btnDanger, input, panel } from "./ui";

interface Props {
  /** Called after an import or wipe so the app re-reads onboarding status and per-section data. */
  onDataChanged: () => void;
}

interface ChosenImport {
  path: string;
  manifest: Manifest;
}

const forgetFormsAndReplies = () => {
  forgetUnsaved();
  forgetAllReplies();
};

const countRecords = ({ tables }: Manifest) => Object.values(tables).reduce((a, b) => a + b, 0);

export function DataPanel({ onDataChanged }: Props) {
  const [exported, setExported] = useState<ExportSummary | null>(null);
  const [chosen, setChosen] = useState<ChosenImport | null>(null);
  const [imported, setImported] = useState<ImportSummary | null>(null);
  const [wipeOpen, setWipeOpen] = useState(false);
  const [typed, setTyped] = useState("");
  const [ignoreKeychain, setIgnoreKeychain] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      await fn();
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const exportData = async () => {
    const path = await learningApi.pickExportFile();
    if (path) setExported(await learningApi.exportData(path));
  };
  const chooseImport = async () => {
    const path = await learningApi.pickImportFile();
    if (!path) return;
    setImported(null);
    setChosen({ path, manifest: await learningApi.inspectExport(path) });
  };
  const importData = async ({ path }: ChosenImport) => {
    setChosen(null);
    setImported(await learningApi.importData(path));
    forgetFormsAndReplies();
    await keepTextAfterImport();
    onDataChanged();
  };

  return (
    <section className={panel} aria-labelledby="data-h">
      <h2 id="data-h" className="font-display text-lg font-semibold tracking-tight">Your data</h2>
      <p className="mt-1 text-sm text-zinc-600 dark:text-zinc-400">
        Everything lives on this computer. Export a copy to move to another computer, or delete it all. An export has your drafts, history, lists and settings. It never has API keys, cookies, your X login or the image files of your drafts.
      </p>

      <div className="mt-4 space-y-2">
        <h3 className="text-sm font-medium">Export</h3>
        <button type="button" className={btn} disabled={busy} onClick={() => void run(exportData)}>Export</button>
        {exported && (
          <p role="status" className="text-sm text-emerald-700 dark:text-emerald-400">
            Saved {formatBytes(exported.bytes)} to <code className="break-all text-xs">{exported.path}</code>
          </p>
        )}
      </div>

      <div className="mt-5 space-y-2">
        <h3 className="text-sm font-medium">Import</h3>
        <p className="text-xs text-zinc-500">Replaces the data on this computer with an export. The app makes a backup first. Then enter your API keys again.</p>
        <button type="button" className={btn} disabled={busy} onClick={() => void run(chooseImport)}>Choose a file</button>
        {chosen && (
          <Modal
            title="Replace your data?"
            onClose={() => setChosen(null)}
            actions={
              <>
                <button type="button" className={btn} onClick={() => setChosen(null)}>Keep my data</button>
                <button type="button" className={btnDanger} disabled={busy} onClick={() => void run(() => importData(chosen))}>Replace my data</button>
              </>
            }
          >
            <p className="text-sm">
              This export is from {chosen.manifest.created_at.slice(0, 10)}, app {chosen.manifest.app_version}, and has {countRecords(chosen.manifest)} records. It replaces all data on this computer. The text that you typed in Write stays.
            </p>
          </Modal>
        )}
        {imported && (
          <div role="status" className="text-sm text-emerald-700 dark:text-emerald-400">
            <p>Imported {imported.rows} records.</p>
            {imported.safety_backup && (
              <p>
                Your data from before is in <code className="break-all text-xs">{imported.safety_backup}</code>
              </p>
            )}
            {imported.warnings.map((w) => (
              <p key={w} className="text-amber-700 dark:text-amber-400">{w}</p>
            ))}
          </div>
        )}
      </div>

      <div className="mt-5 space-y-2 border-t border-zinc-200 pt-4 dark:border-zinc-800">
        <h3 className="text-sm font-medium text-red-700 dark:text-red-400">Delete all data</h3>
        <p className="text-xs text-zinc-500">
          Removes your drafts, the text that you typed in Write, your history, learned style, saved API keys and the X browser profile from this computer. Your posts on X are not touched. This cannot be undone.
        </p>
        {!wipeOpen ? (
          <button type="button" className={btn} onClick={() => setWipeOpen(true)}>Delete everything</button>
        ) : (
          <div className="space-y-2 rounded-lg border border-red-300 p-3 dark:border-red-900">
            <label className="block text-sm">
              Type <strong>{WIPE_CONFIRMATION}</strong> to confirm
              <input aria-label="Type DELETE to confirm" className={`${input} mt-1 w-full`} value={typed} onChange={(e) => setTyped(e.target.value)} autoComplete="off" />
            </label>
            <label className="flex items-center gap-2 text-xs text-zinc-600 dark:text-zinc-400">
              <input type="checkbox" checked={ignoreKeychain} onChange={(e) => setIgnoreKeychain(e.target.checked)} />
              Continue even if saved API keys cannot be removed from local storage
            </label>
            <div className="flex gap-2">
              <button
                type="button"
                className={btnDanger}
                disabled={busy || !canConfirmWipe(typed)}
                onClick={() =>
                  run(async () => {
                    const r = await learningApi.wipe(typed, ignoreKeychain);
                    localStorage.clear();
                    forgetCompose();
                    forgetFormsAndReplies();
                    setWipeOpen(false);
                    setTyped("");
                    setNotice(`Deleted ${r.rows_deleted} records and ${r.files_removed} files.${r.warnings.length ? ` ${r.warnings.join(" ")}` : ""}`);
                    onDataChanged();
                  })
                }
              >
                Delete all data
              </button>
              <button type="button" className={btn} onClick={() => { setWipeOpen(false); setTyped(""); }}>Cancel</button>
            </div>
          </div>
        )}
      </div>

      {error && <p role="alert" className="mt-3 text-sm text-red-600 dark:text-red-400">{error}</p>}
      {notice && <p role="status" className="mt-3 text-sm text-emerald-700 dark:text-emerald-400">{notice}</p>}
    </section>
  );
}
