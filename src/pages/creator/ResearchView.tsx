import { useEffect, useMemo, useState } from "react";
import { btnGhost, btnPrimary, input, muted } from "../../components/ui";
import { inTauri } from "../../lib/api";
import { creatorApi } from "../../lib/creatorApi";
import type { WhatWorked } from "../../lib/growth";
import { growthApi } from "../../lib/growthApi";
import { researchApi, type Learned, type LearnedFrom, type MetaStat, type ResearchApi, type ResearchRun, type TemplateStat } from "../../lib/researchApi";
import type { Generated } from "../../lib/types";
import { WhatWorkedBody, whatWorkedHasContent, type WhatWorkedActions } from "./WhatWorkedView";

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const row = "border-t border-zinc-200 py-4 dark:border-zinc-800";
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

const times = (n: number) => `${n} ${n === 1 ? "time" : "times"}`;
const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** One muted line: how replies drafted with this structure did. */
export function metaSignal(m: MetaStat): string {
  if (m.hit_rate !== null) {
    const used = m.uses > m.measured ? ` · used ${times(m.uses)}` : "";
    return `${m.hits} of ${m.measured} measured replies beat your usual${used}${m.suggest_retire ? " · consider retiring" : ""}`;
  }
  if (m.uses > 0) return `Used ${times(m.uses)} · too early to tell`;
  return "Not used in a sent reply yet";
}

/** One muted line: how posts from this template did. */
export function templateSignal(t: TemplateStat): string {
  if (t.win_rate !== null) {
    return `${Math.round(t.win_rate * 100)}% of posts beat your usual · used ${times(t.uses)}${t.suggest_retire ? " · consider retiring" : ""}`;
  }
  return `Used ${times(t.uses)} · waiting for 24h stats`;
}

/** What a run weighed besides captured posts, or null when it had nothing yet. */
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

function StatRow({ name, signal, action, busy, onAction }: { name: string; signal: string; action: string; busy: boolean; onAction: () => void }) {
  return (
    <li className={`${row} flex items-start justify-between gap-3`}>
      <div className="min-w-0">
        <p className="text-sm font-medium">{name}</p>
        <p className={`mt-0.5 text-xs ${muted}`}>{signal}</p>
      </div>
      <button type="button" className={btnGhost} disabled={busy} onClick={onAction}>
        {action}
      </button>
    </li>
  );
}

/** What landed: folded What worked (own posts) + reply/template stats + earlier runs. */
export function WhatLanded({
  learned,
  currentRunId,
  busy,
  onRetireMeta,
  onRetireTemplate,
  now,
  whatWorked,
  whatWorkedError,
  whatWorkedLoading,
  worked,
}: {
  learned: Learned | null;
  currentRunId?: string;
  busy: string | null;
  onRetireMeta: (id: string, retired: boolean) => void;
  onRetireTemplate: (id: string, retired: boolean) => void;
  now?: number;
  whatWorked?: WhatWorked | null;
  whatWorkedError?: string | null;
  whatWorkedLoading?: boolean;
  worked?: WhatWorkedActions;
}) {
  const metas = learned?.metas.filter((m) => !m.retired) ?? [];
  const templates = learned?.templates.filter((t) => !t.retired) ?? [];
  const retiredMetas = learned?.metas.filter((m) => m.retired) ?? [];
  const retiredTemplates = learned?.templates.filter((t) => t.retired) ?? [];
  const retiredCount = retiredMetas.length + retiredTemplates.length;
  const earlier = learned?.runs.filter((r) => r.id !== currentRunId) ?? [];
  const ownPatterns = whatWorked && whatWorkedHasContent(whatWorked);
  const showLearnedPatterns = !ownPatterns && (learned?.patterns.length ?? 0) > 0;
  const hasWorkedSlot = worked != null;
  const hasLearnedBits = showLearnedPatterns || metas.length > 0 || templates.length > 0 || retiredCount > 0 || earlier.length > 0;
  if (!hasWorkedSlot && !hasLearnedBits && !whatWorkedLoading) return null;

  const ownPosts = learned?.own_posts ?? whatWorked?.mature_posts ?? 0;
  const early = learned?.early ?? whatWorked?.early ?? true;

  return (
    <section aria-label="What landed" className="space-y-5" data-testid="research-landed">
      <div className="space-y-1">
        <h3 className={heading}>What landed</h3>
        <p className={`text-xs ${muted}`}>
          {ownPosts > 0 ? `${early ? "Early read from" : "From"} ${ownPosts} of your posts with 24h stats. ` : ""}
          Research weighs this on its next run.
        </p>
      </div>
      {hasWorkedSlot && (
        <WhatWorkedBody
          data={whatWorked ?? null}
          error={whatWorkedError ?? null}
          loading={whatWorkedLoading ?? false}
          {...worked}
        />
      )}
      {showLearnedPatterns && learned && (
        <ul className="space-y-1 text-sm">
          {learned.patterns.map((p) => (
            <li key={p}>{p}</li>
          ))}
        </ul>
      )}
      {metas.length > 0 && (
        <div>
          <p className={`pb-2 text-xs ${muted}`}>Reply structures</p>
          <ul className="border-b border-zinc-200 dark:border-zinc-800">
            {metas.map((m) => (
              <StatRow key={m.id} name={m.name} signal={metaSignal(m)} action={busy === m.id ? "Retiring..." : "Retire"} busy={busy !== null} onAction={() => onRetireMeta(m.id, true)} />
            ))}
          </ul>
        </div>
      )}
      {templates.length > 0 && (
        <div>
          <p className={`pb-2 text-xs ${muted}`}>Templates</p>
          <ul className="border-b border-zinc-200 dark:border-zinc-800">
            {templates.map((t) => (
              <StatRow key={t.id} name={t.name} signal={templateSignal(t)} action={busy === t.id ? "Retiring..." : "Retire"} busy={busy !== null} onAction={() => onRetireTemplate(t.id, true)} />
            ))}
          </ul>
        </div>
      )}
      {retiredCount > 0 && (
        <details>
          <summary className={`cursor-pointer list-none text-sm ${muted}`}>▸ Retired ({retiredCount})</summary>
          <ul className="mt-2 space-y-1 text-sm">
            {retiredMetas.map((m) => (
              <li key={m.id} className="flex items-center justify-between gap-3">
                <span className={`min-w-0 truncate ${muted}`}>{m.name}</span>
                <button type="button" className={btnGhost} disabled={busy !== null} onClick={() => onRetireMeta(m.id, false)}>
                  Restore
                </button>
              </li>
            ))}
            {retiredTemplates.map((t) => (
              <li key={t.id} className="flex items-center justify-between gap-3">
                <span className={`min-w-0 truncate ${muted}`}>{t.name}</span>
                <button type="button" className={btnGhost} disabled={busy !== null} onClick={() => onRetireTemplate(t.id, false)}>
                  Restore
                </button>
              </li>
            ))}
          </ul>
        </details>
      )}
      {earlier.length > 0 && (
        <details>
          <summary className={`cursor-pointer list-none text-sm ${muted}`}>▸ Earlier runs ({earlier.length})</summary>
          <ul className="mt-2 space-y-1 text-sm">
            {earlier.map((r) => (
              <li key={r.id} className="min-w-0">
                <span className={muted}>
                  {ago(r.created_at, now)} · {plural(r.sample_size, "post")}
                  {r.formats.length > 0 ? " · " : ""}
                </span>
                {r.formats.join(" · ")}
              </li>
            ))}
          </ul>
        </details>
      )}
    </section>
  );
}

/** Presentational part: the stored run as flat hairline rows. */
export function ResearchResults({ run, busy, onAddMeta, now }: { run: ResearchRun; busy: number | null; onAddMeta: (index: number) => void; now?: number }) {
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
        <section aria-label="Formats working now">
          <h3 className={`${heading} pb-3`}>Formats working now</h3>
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
          <p className={`pb-3 text-xs ${muted}`}>Reply structures, not wording. Added ones shape Scout reply drafts.</p>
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
export function ResearchView({
  locked,
  onGoToSettings,
  api: given,
  onVariation,
  onTemplate,
  onCompose,
  onOpenAnalytics,
}: {
  locked: boolean;
  onGoToSettings?: () => void;
  api?: ResearchApi;
  onVariation: (g: Generated, label: string) => void;
  onTemplate: (formatId: string) => void;
  onCompose: () => void;
  onOpenAnalytics?: () => void;
}) {
  const api = useMemo(() => given ?? researchApi(), [given]);
  const [run, setRun] = useState<ResearchRun | null>(null);
  const [topic, setTopic] = useState("");
  const [running, setRunning] = useState(false);
  const [adding, setAdding] = useState<number | null>(null);
  const [learned, setLearned] = useState<Learned | null>(null);
  const [retiring, setRetiring] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [whatWorked, setWhatWorked] = useState<WhatWorked | null>(null);
  const [whatWorkedError, setWhatWorkedError] = useState<string | null>(null);
  const [whatWorkedLoading, setWhatWorkedLoading] = useState(true);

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
    api
      .learned()
      .then((l) => alive && setLearned(l))
      .catch(() => undefined);
    growthApi()
      .whatWorked()
      .then((w) => {
        if (!alive) return;
        setWhatWorked(w);
        setWhatWorkedLoading(false);
      })
      .catch((e) => {
        if (!alive) return;
        setWhatWorkedError(message(e));
        setWhatWorkedLoading(false);
      });
    return () => {
      alive = false;
    };
  }, [api]);

  const research = async () => {
    setRunning(true);
    setError(null);
    try {
      setRun(await api.run(topic));
      setLearned(await api.learned());
      if (!inTauri()) await creatorApi().extractPending();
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
      setLearned(await api.learned());
    } catch (e) {
      setError(message(e));
    } finally {
      setAdding(null);
    }
  };

  const retire = async (kind: "meta" | "template", id: string, retired: boolean) => {
    setRetiring(id);
    setError(null);
    try {
      setLearned(await (kind === "meta" ? api.retireMeta(id, retired) : api.retireTemplate(id, retired)));
    } catch (e) {
      setError(message(e));
    } finally {
      setRetiring(null);
    }
  };

  return (
    <div className="space-y-6" data-testid="research-view">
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
      <WhatLanded
        learned={learned}
        currentRunId={run?.id}
        busy={retiring}
        onRetireMeta={(id, r) => void retire("meta", id, r)}
        onRetireTemplate={(id, r) => void retire("template", id, r)}
        whatWorked={whatWorked}
        whatWorkedError={whatWorkedError}
        whatWorkedLoading={whatWorkedLoading}
        worked={{ locked, onVariation, onTemplate, onCompose, onOpenAnalytics }}
      />
    </div>
  );
}
