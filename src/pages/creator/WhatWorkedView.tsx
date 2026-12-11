import { useEffect, useState } from "react";
import { btn, EmptyBlock, LoadingBlock, muted } from "../../components/ui";
import { creatorApi } from "../../lib/creatorApi";
import { ago, compactCount, growthApi, scoreLabel, type OwnPost, type WhatWorked } from "../../lib/growth";
import type { Generated } from "../../lib/types";

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const link = "hover:text-zinc-950 disabled:opacity-40 dark:hover:text-zinc-50";
const STALE_HOURS = 48;

export function postSignal(p: OwnPost): string {
  return [scoreLabel(p.score), p.impressions != null ? `${compactCount(p.impressions)} views` : null, `${p.replies} ${p.replies === 1 ? "reply" : "replies"}`].filter(Boolean).join(" · ");
}

interface Props {
  locked: boolean;
  onVariation: (g: Generated, label: string) => void;
  onTemplate: (formatId: string) => void;
  onCompose: () => void;
  onOpenAnalytics?: () => void;
}

export function WhatWorkedView({ locked, onVariation, onTemplate, onCompose, onOpenAnalytics }: Props) {
  const g = growthApi();
  const [data, setData] = useState<WhatWorked | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  useEffect(() => {
    g.whatWorked()
      .then(setData)
      .catch((e) => setNote(message(e)));
  }, [g]);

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

  if (!data) return note ? <p className="text-sm text-rose-600 dark:text-rose-400">{note}</p> : <LoadingBlock label="Loading your posts" />;

  if (data.total_posts === 0)
    return (
      <EmptyBlock action={onOpenAnalytics && <button type="button" className={btn} onClick={onOpenAnalytics}>Open Analytics</button>}>
        Sync stats to see what worked.
      </EmptyBlock>
    );
  if (data.mature_posts < 3)
    return (
      <EmptyBlock action={<button type="button" className={btn} onClick={onCompose}>Go to Compose</button>}>
        Needs 3 posts with 24h data. You have {data.mature_posts}.
      </EmptyBlock>
    );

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
    <div className="space-y-6">
      <section className="space-y-1">
        <p className={`text-sm ${muted}`}>
          {data.early ? "Early read" : "Read"} from {data.mature_posts} posts with 24h data
          {stale && data.latest_capture ? ` · stats from ${ago(data.latest_capture)}` : ""}
        </p>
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
      </section>
      {note && <p className={`text-sm ${muted}`}>{note}</p>}
      {data.worked.length > 0 && (
        <section>
          <h3 className="text-sm font-medium">Worked</h3>
          <ul className="mt-1 divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">{data.worked.map((p) => row(p, true))}</ul>
        </section>
      )}
      {data.didnt.length > 0 && (
        <section>
          <h3 className={`text-sm font-medium ${muted}`}>Didn't</h3>
          <ul className="mt-1 divide-y divide-zinc-200 border-y border-zinc-200 opacity-80 dark:divide-zinc-800 dark:border-zinc-800">{data.didnt.map((p) => row(p, false))}</ul>
        </section>
      )}
      {onOpenAnalytics && (
        <button type="button" className={`text-sm underline ${muted}`} onClick={onOpenAnalytics}>
          See charts in Analytics →
        </button>
      )}
    </div>
  );
}
