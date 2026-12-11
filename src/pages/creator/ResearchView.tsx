import { useEffect, useMemo, useState } from "react";
import { btnGhost, btnPrimary, input, muted } from "../../components/ui";
import { researchApi, type ResearchApi, type ResearchRun } from "../../lib/researchApi";

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const row = "border-t border-zinc-200 py-3 dark:border-zinc-800";
const heading = "text-sm font-medium";

export function ago(iso: string, now = Date.now()): string {
  const mins = Math.max(0, Math.round((now - new Date(iso).getTime()) / 60_000));
  if (mins < 1) return "just now";
  if (mins < 60) return `${mins} min ago`;
  const h = Math.round(mins / 60);
  if (h < 24) return `${h} h ago`;
  const d = Math.round(h / 24);
  return `${d} ${d === 1 ? "day" : "days"} ago`;
}

export function sampleLine(run: ResearchRun, now = Date.now()): string {
  const niche = run.terms.length ? ` in ${run.terms.join(", ")}` : "";
  return `From ${run.sample_size} captured posts${niche} · top ${run.top_size} compared with the rest · updated ${ago(run.created_at, now)}`;
}

/** Presentational part: the stored run as flat hairline rows. */
export function ResearchResults({ run, busy, onAddMeta, now }: { run: ResearchRun; busy: number | null; onAddMeta: (index: number) => void; now?: number }) {
  return (
    <div className="space-y-6">
      <p className={`text-xs ${muted}`} data-testid="research-sample">
        {sampleLine(run, now)}
      </p>

      {run.formats.length > 0 && (
        <section aria-label="Formats working now">
          <h3 className={`${heading} pb-2`}>Formats working now</h3>
          <ul className="border-b border-zinc-200 dark:border-zinc-800">
            {run.formats.map((f) => (
              <li key={f.name} className={row}>
                <p className="text-sm font-medium">{f.name}</p>
                <p className="mt-0.5 text-sm">{f.structure}</p>
                {f.why && <p className={`mt-1 text-xs ${muted}`}>{f.why}</p>}
              </li>
            ))}
          </ul>
        </section>
      )}

      {run.avoid.length > 0 && (
        <p className={`text-xs ${muted}`} data-testid="research-avoid">
          Avoid now: {run.avoid.join(" ")}
        </p>
      )}

      {run.comment_metas.length > 0 && (
        <section aria-label="Comment voice">
          <h3 className={heading}>Comment voice</h3>
          <p className={`pb-2 text-xs ${muted}`}>Reply structures, not wording. Added ones shape Scout reply drafts.</p>
          <ul className="border-b border-zinc-200 dark:border-zinc-800">
            {run.comment_metas.map((m, i) => {
              const added = run.added.includes(i);
              return (
                <li key={m.name} className={`${row} flex items-start justify-between gap-3`}>
                  <div className="min-w-0">
                    <p className="text-sm font-medium">{m.name}</p>
                    <p className="mt-0.5 text-sm">{m.pattern}</p>
                    {m.when_to_use && <p className={`mt-1 text-xs ${muted}`}>Fits: {m.when_to_use}</p>}
                  </div>
                  {added ? (
                    <span className={`shrink-0 py-1.5 text-sm ${muted}`}>In your voice ✓</span>
                  ) : (
                    <button type="button" className={btnGhost} disabled={busy !== null} onClick={() => onAddMeta(i)}>
                      {busy === i ? "Adding..." : "Add to voice"}
                    </button>
                  )}
                </li>
              );
            })}
          </ul>
        </section>
      )}
    </div>
  );
}

/** Growth hacking > Research. Opening it reads the last stored run only; `Run research` calls the model once. */
export function ResearchView({ locked, onGoToSettings, api: given }: { locked: boolean; onGoToSettings?: () => void; api?: ResearchApi }) {
  const api = useMemo(() => given ?? researchApi(), [given]);
  const [run, setRun] = useState<ResearchRun | null>(null);
  const [topic, setTopic] = useState("");
  const [running, setRunning] = useState(false);
  const [adding, setAdding] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    api
      .last()
      .then((r) => {
        if (!alive || !r) return;
        setRun(r);
        setTopic((t) => t || r.terms.join(", "));
      })
      .catch((e) => alive && setError(message(e)));
    return () => {
      alive = false;
    };
  }, [api]);

  const research = async () => {
    setRunning(true);
    setError(null);
    try {
      setRun(await api.run(topic));
    } catch (e) {
      setError(message(e));
    } finally {
      setRunning(false);
    }
  };

  const addMeta = async (index: number) => {
    if (!run) return;
    setAdding(index);
    setError(null);
    try {
      setRun(await api.addMeta(run.id, index));
    } catch (e) {
      setError(message(e));
    } finally {
      setAdding(null);
    }
  };

  return (
    <div className="space-y-4" data-testid="research-view">
      <form
        className="flex flex-wrap items-center gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          void research();
        }}
      >
        <label className="min-w-56 flex-1">
          <span className="sr-only">Topic</span>
          <input value={topic} maxLength={300} onChange={(e) => setTopic(e.target.value)} placeholder="Leave blank to use your topics" className={`${input} w-full`} />
        </label>
        <button type="submit" className={btnPrimary} disabled={running || locked}>
          {running ? "Researching..." : "Run research"}
        </button>
      </form>
      {error && (
        <p className={`text-sm ${muted}`} role="status">
          {error}
          {onGoToSettings && error.includes("Settings") && (
            <button type="button" className={`${btnGhost} ml-1`} onClick={onGoToSettings}>
              Open Settings
            </button>
          )}
        </p>
      )}
      {run ? (
        <ResearchResults run={run} busy={adding} onAddMeta={(i) => void addMeta(i)} />
      ) : (
        !error && <p className={`text-sm ${muted}`}>Compares posts Scout already captured in your niches. Nothing is read from X when you run it.</p>
      )}
    </div>
  );
}
