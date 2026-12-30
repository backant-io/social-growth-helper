import { useState } from "react";
import { btn, btnPrimary, Disclosure, field, Modal, Notice } from "../components/ui";
import { analyticsApi } from "./api";
import { chartNote, WidgetChartRenderer } from "./charts/ChartPrimitives";
import type { BuilderRouteStatus, DashboardWidget, WidgetQueryResult, WidgetSpec } from "./types";

interface RepromptBuilderModalProps {
  existingWidget: DashboardWidget | null;
  windowDays: number;
  builderRoute: BuilderRouteStatus;
  onAccept: (spec: WidgetSpec, sourcePrompt: string) => Promise<void>;
  onClose: () => void;
}

const PROMPT_SUGGESTIONS = [
  "Weekly reply impressions stacked by AI model",
  "Scatter of my edits and impressions",
  "Heatmap of reply time and author size",
  "Funnel of impressions by post type",
  "Table of my best templates",
];

export function RepromptBuilderModal({
  existingWidget,
  windowDays,
  builderRoute,
  onAccept,
  onClose,
}: RepromptBuilderModalProps) {
  const [prompt, setPrompt] = useState(existingWidget?.source_prompt ?? "");
  const [draftSpec, setDraftSpec] = useState<WidgetSpec | null>(existingWidget?.spec ?? null);
  const [previewData, setPreviewData] = useState<WidgetQueryResult | null>(null);
  const [summary, setSummary] = useState<string | null>(null);
  const [rawJson, setRawJson] = useState(existingWidget ? JSON.stringify(existingWidget.spec, null, 2) : "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function run(work: () => Promise<void>) {
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  }

  const build = (text: string, base: WidgetSpec | null) =>
    run(async () => {
      const res = await analyticsApi.repromptWidget(text, base, windowDays);
      setDraftSpec(res.spec);
      setPreviewData(res.preview);
      setRawJson(JSON.stringify(res.spec, null, 2));
      setSummary(res.summary);
    });

  const previewJson = () =>
    run(async () => {
      const [spec, data] = await analyticsApi.previewSpecJson(rawJson, windowDays);
      setDraftSpec(spec);
      setPreviewData(data);
      setSummary(null);
    });

  const accept = () =>
    run(async () => {
      if (!draftSpec) return;
      await onAccept(draftSpec, prompt.trim() || draftSpec.title);
      onClose();
    });

  return (
    <Modal
      wide
      title={existingWidget ? `Change: ${existingWidget.title}` : "Add a chart"}
      onClose={onClose}
      actions={
        <>
          <button type="button" onClick={onClose} className={btn}>
            Cancel
          </button>
          <button type="button" disabled={busy || !draftSpec} onClick={() => void accept()} className={btnPrimary}>
            {existingWidget ? "Save" : "Add"}
          </button>
        </>
      }
    >
      <div className="space-y-4">
        <form
          className="flex gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            if (prompt.trim()) void build(prompt.trim(), draftSpec);
          }}
        >
          <input
            data-autofocus
            type="text"
            aria-label={draftSpec ? "What do you want to change?" : "What do you want to see?"}
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
            placeholder={draftSpec ? `Change it, for example "only Claude" or "${draftSpec.window_days === null ? "last 7 days" : "same days as the page"}"` : "What do you want to see?"}
            className={`${field} flex-1`}
          />
          <button type="submit" disabled={busy || !prompt.trim()} className={btn}>
            {busy ? "Building…" : "Preview"}
          </button>
        </form>
        {!builderRoute.configured && <p className="text-xs text-zinc-500">No AI model for charts. Simple requests work.</p>}

        {!existingWidget && (
          <div className="flex flex-wrap gap-1.5">
            {PROMPT_SUGGESTIONS.map((suggestion) => (
              <button
                key={suggestion}
                type="button"
                disabled={busy}
                onClick={() => {
                  setPrompt(suggestion);
                  void build(suggestion, null);
                }}
                className="rounded-full border border-zinc-300 px-2.5 py-1 text-xs text-zinc-600 hover:border-zinc-900 disabled:opacity-40 dark:border-zinc-700 dark:text-zinc-300 dark:hover:border-zinc-300"
              >
                {suggestion}
              </button>
            ))}
          </div>
        )}

        {error && <Notice tone="error">{error}</Notice>}

        {draftSpec && previewData && (
          <section aria-label="Preview" className="space-y-3 rounded-xl border border-zinc-200 p-4 dark:border-zinc-800">
            <div>
              <h3 className="text-sm font-medium">{draftSpec.title}</h3>
              {draftSpec.chart_type !== "kpi" && <p className="mt-0.5 text-xs text-zinc-500">{chartNote(draftSpec, previewData)}</p>}
              {summary && <p className="mt-0.5 text-xs text-zinc-500">{summary}</p>}
            </div>
            <WidgetChartRenderer spec={draftSpec} data={previewData} />
          </section>
        )}

        <Disclosure summary="Edit as JSON">
          <textarea
            rows={9}
            aria-label="Chart as JSON"
            value={rawJson}
            onChange={(e) => setRawJson(e.target.value)}
            placeholder='{"title":"...","view":"v_analytics_by_model","chart_type":"bar",...}'
            className={`${field} font-mono text-xs`}
          />
          <div className="flex justify-end">
            <button type="button" disabled={busy || !rawJson.trim()} onClick={() => void previewJson()} className={btn}>
              Preview this JSON
            </button>
          </div>
        </Disclosure>
      </div>
    </Modal>
  );
}
