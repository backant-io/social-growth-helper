import { useCallback, useEffect, useState } from "react";
import { DiffView } from "./DiffView";
import { InsightCard } from "./InsightCard";
import { learningApi } from "./api";
import { diffSummary, targetLabel } from "./model";
import type { ChangelogEntry, ExampleInfo, Insight, LearningOverview, Patch, ReflectionMode, Signals, VersionInfo } from "./types";
import { btnPrimary, Disclosure, EmptyBlock, LoadingBlock, Modal, Notice } from "../components/ui";
import { btn, panel } from "./ui";

interface Props {
  onProposedChange?: (count: number) => void;
}

function fmtDate(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? iso : d.toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" });
}

function emptyText({ examined, missing, last_run }: Signals): string {
  if (!examined) return missing.join(" ");
  const checked = last_run ? `${examined} Last checked ${fmtDate(last_run.started_at)}.` : "The app compares its drafts with the texts that you sent.";
  return [checked, ...missing].join(" ");
}

export function LearningPage({ onProposedChange }: Props) {
  const [data, setData] = useState<LearningOverview | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ kind: "ok" | "error"; text: string } | null>(null);
  const [historyKey, setHistoryKey] = useState(0);

  const load = useCallback(async () => {
    const d = await learningApi.overview();
    setData(d);
    onProposedChange?.(d.proposed.length);
  }, [onProposedChange]);

  useEffect(() => {
    load().catch((e: Error) => setMessage({ kind: "error", text: e.message }));
  }, [load]);

  const run = async (fn: () => Promise<string | void>) => {
    setBusy(true);
    setMessage(null);
    try {
      const ok = await fn();
      if (ok) setMessage({ kind: "ok", text: ok });
    } catch (e) {
      setMessage({ kind: "error", text: (e as Error).message });
    } finally {
      await load().catch(() => undefined);
      setHistoryKey((k) => k + 1);
      setBusy(false);
    }
  };

  const reflect = (mode: ReflectionMode) =>
    run(async () => {
      const r = await learningApi.reflect(mode);
      return r.insights_created > 0 ? `${r.insights_created} new ${r.insights_created === 1 ? "suggestion" : "suggestions"}. ${r.note}` : r.note;
    });

  const accept = (i: Insight, edited: Patch | null) =>
    run(async () => {
      await learningApi.accept(i.id, edited);
      return "Applied. You can undo it below.";
    });

  const reject = (i: Insight) =>
    run(async () => {
      await learningApi.reject(i.id);
      return "Rejected. This suggestion will not come back.";
    });

  if (!data) return message ? <Notice tone="error">{message.text}</Notice> : <LoadingBlock label="Loading suggestions" />;

  const { signals } = data;
  const lookButton = (
    <button type="button" className={btn} disabled={busy} onClick={() => reflect("deep")}>
      {busy ? "Looking…" : "Look for suggestions"}
    </button>
  );

  return (
    <div className="space-y-6" role="tabpanel" aria-label="Suggestions">
      {message && <Notice tone={message.kind === "error" ? "error" : "ok"}>{message.text}</Notice>}
      {data.proposed.length === 0 ? (
        <EmptyBlock title={signals.examined ? "Nothing to review" : "Not enough data yet"} action={lookButton}>
          {message && message.text === signals.last_run?.note ? null : emptyText(signals)}
        </EmptyBlock>
      ) : (
        <>
          {data.proposed.map((i) => (
            <InsightCard key={i.id} insight={i} busy={busy} onAccept={accept} onReject={reject} />
          ))}
          {lookButton}
        </>
      )}
      <Disclosure summary="Changes until now">
        <HistoryTab key={historyKey} data={data} busy={busy} run={run} />
      </Disclosure>
    </div>
  );
}

function HistoryTab({ data, busy, run }: { data: LearningOverview; busy: boolean; run: (fn: () => Promise<string | void>) => Promise<void> }) {
  const [rubric, setRubric] = useState<VersionInfo[]>([]);
  const [changelog, setChangelog] = useState<ChangelogEntry[]>([]);
  const [examples, setExamples] = useState<ExampleInfo[]>([]);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [goBackTo, setGoBackTo] = useState<number | null>(null);

  useEffect(() => {
    Promise.all([learningApi.rubricVersions(), learningApi.changelog(), learningApi.examples()])
      .then(([versions, log, ex]) => {
        setRubric(versions);
        setChangelog(log);
        setExamples(ex);
      })
      .catch((e: Error) => setLoadError(e.message));
  }, [data]);

  const activeV = rubric.find((v) => v.is_active)?.version ?? 0;
  return (
    <div className="space-y-4">
      {loadError && <p role="alert" className="text-sm text-red-600">{loadError}</p>}
      {goBackTo !== null && (
        <Modal
          title={`Go back to version ${goBackTo}?`}
          onClose={() => setGoBackTo(null)}
          actions={
            <>
              <button type="button" className={btn} onClick={() => setGoBackTo(null)}>
                Cancel
              </button>
              <button
                type="button"
                data-autofocus
                className={btnPrimary}
                onClick={() => {
                  setGoBackTo(null);
                  void run(async () => {
                    await learningApi.rollbackRubric(goBackTo);
                    return `Rolled back to version ${goBackTo}.`;
                  });
                }}
              >
                Go back
              </button>
            </>
          }
        >
          <p className="text-sm">Scout then uses this version. Newer versions stay in the list.</p>
        </Modal>
      )}

      <section className={panel} aria-label="Scout rubric versions">
        <h2 className="font-display text-lg font-semibold tracking-tight">Scout rubric</h2>
        {rubric.length === 0 ? (
          <p className="mt-1 text-sm text-zinc-500">No versions yet. The first change you apply creates one.</p>
        ) : (
          <ul className="mt-2 space-y-2">
            {rubric.map((v) => {
              const sum = diffSummary(v.diff);
              return (
                <li key={v.version} className="rounded-lg border border-zinc-200 p-2 dark:border-zinc-800">
                  <div className="flex items-center justify-between gap-2 text-sm">
                    <span>
                      Version {v.version} <span className="text-xs text-zinc-500">{fmtDate(v.created_at)}</span>
                      {v.is_active && <span className="ml-2 rounded-full bg-emerald-100 px-2 py-0.5 text-xs text-emerald-800 dark:bg-emerald-950 dark:text-emerald-300">Active</span>}
                    </span>
                    {!v.is_active && v.version < activeV && (
                      <button
                        type="button"
                        className={btn}
                        disabled={busy}
                        onClick={() => setGoBackTo(v.version)}
                      >
                        Roll back to this
                      </button>
                    )}
                  </div>
                  {v.diff.length > 0 && (
                    <details className="mt-1">
                      <summary className="cursor-pointer text-xs text-zinc-500">What changed (+{sum.added} / -{sum.removed})</summary>
                      <div className="mt-1"><DiffView diff={v.diff} label={`Scout rubric version ${v.version} changes`} /></div>
                    </details>
                  )}
                </li>
              );
            })}
          </ul>
        )}
        <p className="mt-3 text-xs text-zinc-500">Style guide versions, including rollback, are in the tab Your voice.</p>
      </section>

      <section className={panel} aria-label="Examples">
        <h2 className="font-display text-lg font-semibold tracking-tight">Kept examples</h2>
        <p className="mt-1 text-xs text-zinc-500">Replies you chose to keep. They guide the voice of future drafts.</p>
        {examples.length === 0 ? (
          <p className="mt-2 text-sm text-zinc-500">Nothing here yet.</p>
        ) : (
          <ul className="mt-2 space-y-2">
            {examples.map((e) => (
              <li key={e.id} className="flex items-start justify-between gap-3 rounded-lg border border-zinc-200 p-2 text-sm dark:border-zinc-800">
                <div className="min-w-0">
                  <p className="break-words">{e.example_text}</p>
                  {e.why_it_works && <p className="mt-0.5 text-xs text-zinc-500">{e.why_it_works}</p>}
                </div>
                <button type="button" className={btn} disabled={busy} onClick={() => void run(async () => { await learningApi.removeExample(e.id); return "Example removed."; })}>
                  Remove
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className={panel} aria-label="Change log">
        <h2 className="font-display text-lg font-semibold tracking-tight">Change log</h2>
        {changelog.length === 0 ? (
          <p className="mt-2 text-sm text-zinc-500">No changes yet.</p>
        ) : (
          <ul className="mt-2 space-y-1 text-sm">
            {changelog.map((c) => (
              <li key={c.id} className="flex justify-between gap-2">
                <span>
                  {c.action === "accepted" ? "Applied" : "Rolled back"} {targetLabel(c.kind).toLowerCase()}
                  {c.from_version !== null && c.to_version !== null ? ` (v${c.from_version} to v${c.to_version})` : ""}
                </span>
                <span className="text-xs text-zinc-500">{fmtDate(c.created_at)}</span>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
