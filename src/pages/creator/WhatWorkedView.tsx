import { useState } from "react";
import { muted } from "../../components/ui";
import { creatorApi } from "../../lib/creatorApi";
import { ago, compactCount, scoreLabel, type OwnPost, type WhatWorked } from "../../lib/growth";
import { growthApi } from "../../lib/growthApi";
import type { Generated } from "../../lib/types";

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const link = "hover:text-zinc-950 disabled:opacity-40 dark:hover:text-zinc-50";
const STALE_HOURS = 48;

export function postSignal(p: OwnPost): string {
  return [scoreLabel(p.score), p.impressions != null ? `${compactCount(p.impressions)} views` : null, `${p.replies} ${p.replies === 1 ? "reply" : "replies"}`].filter(Boolean).join(" · ");
}

/** Whether the What worked payload has patterns or post lists to accumulate under What landed. */
export function whatWorkedHasContent(data: WhatWorked): boolean {
  return data.patterns.length > 0 || data.worked.length > 0 || data.didnt.length > 0;
}

export interface WhatWorkedActions {
  locked: boolean;
  onVariation: (g: Generated, label: string) => void;
  onTemplate: (formatId: string) => void;
  onCompose: () => void;
  onOpenAnalytics?: () => void;
}

/** Own-post patterns and Worked / Didn't rows for Research → What landed. */
export function WhatWorkedBody({
  data,
  error,
  loading,
  locked,
  onVariation,
  onTemplate,
  onCompose,
  onOpenAnalytics,
}: {
  data: WhatWorked | null;
  error: string | null;
  loading: boolean;
} & WhatWorkedActions) {
  const g = growthApi();
  const [busy, setBusy] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const fromOwn = async (p: OwnPost, variation: boolean) => {
    setBusy(p.platform_post_id);
    setNote(null);
    try {
      const id = await g.ownPostCandidate(p.platform_post_id);
      if (variation) onVariation(await creatorApi().variation(id), "Variation of your post");
      else {
        await creatorApi().extract(id);
        setNote("Template ready in Compose.");
      }
    } catch (e) {
      setNote(message(e));
    } finally {
      setBusy(null);
    }
  };

  if (loading) {
    return (
      <p className={`text-xs ${muted}`} role="status">
        Loading your posts…
      </p>
    );
  }

  if (!data) {
    return error ? (
      <p className={`text-sm ${muted}`} role="status">
        {error}
      </p>
    ) : null;
  }

  if (data.total_posts === 0) {
    return (
      <p className={`text-sm ${muted}`}>
        Sync stats to see which of your posts worked.
        {onOpenAnalytics && (
          <>
            {" "}
            <button type="button" className={`underline ${link}`} onClick={onOpenAnalytics}>
              Open Analytics
            </button>
          </>
        )}
      </p>
    );
  }

  if (data.mature_posts < 3) {
    return (
      <p className={`text-sm ${muted}`}>
        Needs 3 posts with 24h data. You have {data.mature_posts}.{" "}
        <button type="button" className={`underline ${link}`} onClick={onCompose}>
          Go to Compose
        </button>
      </p>
    );
  }

  const stale = data.latest_capture && (Date.now() - Date.parse(data.latest_capture)) / 3_600_000 > STALE_HOURS;
  const row = (p: OwnPost, winner: boolean) => (
    <li key={p.platform_post_id} className="space-y-1 py-3">
      <p className="line-clamp-2 text-sm">{p.text}</p>
      <p className={`text-xs ${muted}`}>
        {[p.template_name, p.template_from ? `Template from @${p.template_from}` : null, p.posted_at ? ago(p.posted_at) : null].filter(Boolean).join(" · ")}
      </p>
      <p className={`flex flex-wrap items-center justify-between gap-2 text-xs ${muted}`}>
        <span>{postSignal(p)}</span>
        <a className="underline" href={p.url} target="_blank" rel="noreferrer">
          View on X ↗
        </a>
      </p>
      <p className={`flex flex-wrap gap-3 text-sm ${muted}`}>
        {winner ? (
          <>
            <button type="button" className={link} disabled={busy !== null || locked} onClick={() => void fromOwn(p, false)}>
              Make a template
            </button>
            <button type="button" className={link} disabled={busy !== null || locked} onClick={() => void fromOwn(p, true)}>
              Write a variation
            </button>
          </>
        ) : (
          <button type="button" className={link} onClick={onCompose}>
            Try a different template
          </button>
        )}
      </p>
    </li>
  );

  return (
    <div className="space-y-4" data-testid="what-worked-landed">
      <div className="space-y-1">
        {stale && data.latest_capture && <p className={`text-xs ${muted}`}>Stats from {ago(data.latest_capture)}</p>}
        {data.patterns.length === 0 ? (
          <p className="text-sm">No clear pattern yet.</p>
        ) : (
          data.patterns.map((p) => (
            <p key={p.text} className="text-sm">
              {p.text}
              {p.template_id && (
                <>
                  {" "}
                  <button type="button" className={`text-xs underline ${muted}`} onClick={() => onTemplate(p.template_id!)}>
                    Try this pattern
                  </button>
                </>
              )}
            </p>
          ))
        )}
      </div>
      {note && <p className={`text-sm ${muted}`}>{note}</p>}
      {data.worked.length > 0 && (
        <div>
          <h4 className="text-sm font-medium">Worked</h4>
          <ul className="mt-1 divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">{data.worked.map((p) => row(p, true))}</ul>
        </div>
      )}
      {data.didnt.length > 0 && (
        <div>
          <h4 className={`text-sm font-medium ${muted}`}>Didn't</h4>
          <ul className="mt-1 divide-y divide-zinc-200 border-y border-zinc-200 opacity-80 dark:divide-zinc-800 dark:border-zinc-800">{data.didnt.map((p) => row(p, false))}</ul>
        </div>
      )}
      {onOpenAnalytics && (
        <button type="button" className={`text-sm underline ${muted}`} onClick={onOpenAnalytics}>
          See charts in Analytics →
        </button>
      )}
    </div>
  );
}
