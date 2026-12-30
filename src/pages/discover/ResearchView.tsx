import { useState } from "react";
import { ReadFailure } from "../../components/ReadFailure";
import { btn, btnGhost, btnPrimary, input, muted } from "../../components/ui";
import { errorText, parseLlmError } from "../../lib/errors";
import { ago } from "../../lib/growth";
import { researchApi, type LearnedFrom, type ResearchRun } from "../../lib/researchApi";
import { useLoaded } from "../../lib/useLoaded";

const row = "border-t border-zinc-200 py-4 dark:border-zinc-800";
const heading = "text-sm font-medium";

export function sampleLine(run: ResearchRun, now = Date.now()): string {
  const niche = run.terms.length ? ` in ${run.terms.join(", ")}` : "";
  return `From ${run.sample_size} captured posts${niche} · top ${run.top_size} compared with the rest · updated ${ago(run.created_at, now)}`;
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

export function weighedLine(lf: LearnedFrom | undefined): string | null {
  if (!lf) return null;
  const parts = [
    lf.own_posts > 0 ? `${lf.own_posts} of your posts` : null,
    lf.measured_replies > 0 ? plural(lf.measured_replies, "measured reply", "measured replies") : null,
    lf.prior_runs > 0 ? plural(lf.prior_runs, "earlier run") : null,
  ].filter((p): p is string => p !== null);
  if (parts.length === 0) return null;
  const list = parts.length === 1 ? parts[0] : `${parts.slice(0, -1).join(", ")} and ${parts[parts.length - 1]}`;
  return `Also weighed ${list}`;
}

export function ResearchResults({ run, busy, onWrite, onAddMeta, now }: { run: ResearchRun; busy: number | null; onWrite: (index: number) => void; onAddMeta: (index: number) => void; now?: number }) {
  return (
    <div className="space-y-8">
      <p className={`text-xs ${muted}`} data-testid="research-sample">
        {sampleLine(run, now)}
        {weighedLine(run.learned_from) && (
          <>
            <br />
            {weighedLine(run.learned_from)}
          </>
        )}
      </p>

      {run.formats.length > 0 && (
        <section aria-label="Formats that work now">
          <h2 className={`${heading} pb-3`}>Formats that work now</h2>
          <ul className="border-b border-zinc-200 dark:border-zinc-800">
            {run.formats.map((f, i) => (
              <li key={f.name} className={`${row} flex items-start justify-between gap-3`}>
                <div className="min-w-0">
                  <p className="text-sm font-medium">{f.name}</p>
                  <p className="mt-0.5 text-sm">{f.structure}</p>
                  {f.why && <p className={`mt-1 text-xs ${muted}`}>{f.why}</p>}
                </div>
                <button type="button" className={`${btn} shrink-0`} onClick={() => onWrite(i)}>
                  Write from this
                </button>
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
        <section aria-label="Reply structures">
          <h2 className={heading}>Reply structures</h2>
          <p className={`pb-3 text-xs ${muted}`}>Added structures shape the replies that Scout drafts.</p>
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
                      {busy === i ? "Adding…" : "Add to voice"}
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

const loadLast = () => researchApi().last();

export function ResearchView({ onWrite, onScout, onConnect }: { onWrite: (run: ResearchRun, index: number) => void; onScout: () => void; onConnect: () => void }) {
  const last = useLoaded(loadLast);
  const [typed, setTyped] = useState<string | null>(null);
  const [busy, setBusy] = useState<"run" | number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tooFew, setTooFew] = useState<number | null>(null);
  const run = last.value;
  const topic = typed ?? run?.terms.join(", ") ?? "";

  const work = async (job: "run" | number, start: () => Promise<unknown>) => {
    setBusy(job);
    setError(null);
    setTooFew(null);
    try {
      await start();
      await last.reload();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  };

  return (
    <div role="tabpanel" aria-label="Research" className="space-y-6">
      <form
        className="flex flex-wrap items-center gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          void work("run", async () => {
            const outcome = await researchApi().run(topic);
            if (outcome.kind === "too_few_posts") setTooFew(outcome.found);
          });
        }}
      >
        <label className="min-w-56 flex-1">
          <span className="sr-only">Topic</span>
          <input value={topic} maxLength={300} onChange={(e) => setTyped(e.target.value)} placeholder="Leave empty to use your topics" className={`${input} w-full`} />
        </label>
        <button type="submit" className={btnPrimary} disabled={busy !== null}>
          {busy === "run" ? "Researching…" : "Run research"}
        </button>
      </form>
      {last.error && <ReadFailure what="your last research" error={last.error} reload={last.reload} />}
      {tooFew !== null && (
        <p role="alert" className="flex flex-wrap items-center gap-3 text-sm">
          <span>{tooFew === 0 ? "No stored post is about this topic." : `Only ${plural(tooFew, "stored post is", "stored posts are")} about this topic.`} Run Scout for a while, or use a wider topic.</span>
          <button type="button" className={btn} onClick={onScout}>
            Open Scout
          </button>
        </p>
      )}
      {error && (
        <p role="alert" className="flex flex-wrap items-center gap-3 text-sm">
          <span>{parseLlmError(error).message}</span>
          <button type="button" className={btn} onClick={onConnect}>
            Check the AI
          </button>
        </p>
      )}
      {run ? (
        <ResearchResults run={run} busy={typeof busy === "number" ? busy : null} onWrite={(index) => onWrite(run, index)} onAddMeta={(index) => void work(index, () => researchApi().addMeta(run.id, index))} />
      ) : (
        !error &&
        !last.error &&
        tooFew === null && <p className={`text-sm ${muted}`}>Compares the posts that Scout read in your topics and shows which formats do well now.</p>
      )}
    </div>
  );
}
