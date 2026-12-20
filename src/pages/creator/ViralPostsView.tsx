import { useCallback, useEffect, useState } from "react";
import { btnGhost, btnPrimary, LoadingBlock, muted } from "../../components/ui";
import { XPostCard } from "../../components/XPostCard";
import { candidateInsights, xPostUrl } from "../../lib/creator";
import { creatorApi } from "../../lib/creatorApi";
import { growthApi } from "../../lib/growthApi";
import type { FormatCandidate, FormatRecord, Generated } from "../../lib/types";

const VISIBLE = 6;
const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

const SIGNAL_WORD: Record<string, string> = { Reach: "reach", Engagement: "engagement", "Saves per like": "saves" };

/** "Virality 74 · 45x reach · 23% saves" */
export function viralSignal(c: Pick<FormatCandidate, "metrics" | "author_followers" | "virality_score">): string {
  return candidateInsights(c)
    .map((i) => (i.label === "Virality" ? `Virality ${i.value}` : `${i.value.replace(" followers", "")} ${SIGNAL_WORD[i.label] ?? i.label.toLowerCase()}`))
    .join(" · ");
}

interface Props {
  locked: boolean;
  refreshKey: number;
  onVariation: (g: Generated, label: string) => void;
  onCreateTemplates: () => Promise<void>;
  onPendingChange: (n: number) => void;
}

export function ViralPostsView({ locked, refreshKey, onVariation, onCreateTemplates, onPendingChange }: Props) {
  const capi = creatorApi();
  const [posts, setPosts] = useState<FormatCandidate[] | null>(null);
  const [formats, setFormats] = useState<FormatRecord[]>([]);
  const [filter, setFilter] = useState<"pending" | "all">("pending");
  const [showAll, setShowAll] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    const [pending, done, f] = await Promise.all([capi.candidates("pending"), capi.candidates("extracted"), capi.formats("working", true)]);
    setPosts([...pending, ...done].sort((a, b) => b.virality_score - a.virality_score));
    setFormats(f);
    onPendingChange(pending.length);
  }, [capi, onPendingChange]);

  useEffect(() => {
    load().catch((e) => setError(message(e)));
  }, [load, refreshKey]);

  const run = async (label: string, fn: () => Promise<void>) => {
    setBusy(label);
    setError(null);
    setNote(null);
    try {
      await fn();
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(null);
    }
  };

  if (!posts) return <LoadingBlock label="Loading viral posts" />;
  const pending = posts.filter((p) => p.status === "pending");
  const list = filter === "pending" ? pending : posts;
  const shown = showAll ? list : list.slice(0, VISIBLE);
  const nameOf = (id: string | null) => formats.find((f) => f.id === id)?.name;

  if (posts.length === 0) {
    return (
      <div className="space-y-1">
        <p className="text-sm font-medium">No viral posts yet</p>
        <p className={`text-sm ${muted}`}>Scout sessions and watchlist scans will fill this tab.</p>
      </div>
    );
  }

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3 text-sm">
        <div role="group" aria-label="Which posts" className={`flex items-center gap-1 ${muted}`}>
          <button type="button" className={filter === "pending" ? "font-medium text-zinc-950 dark:text-zinc-50" : "hover:text-zinc-950 dark:hover:text-zinc-50"} aria-pressed={filter === "pending"} onClick={() => setFilter("pending")}>
            Pending ({pending.length})
          </button>
          <span aria-hidden="true">·</span>
          <button type="button" className={filter === "all" ? "font-medium text-zinc-950 dark:text-zinc-50" : "hover:text-zinc-950 dark:hover:text-zinc-50"} aria-pressed={filter === "all"} onClick={() => setFilter("all")}>
            All ({posts.length})
          </button>
        </div>
        <button type="button" className={btnPrimary} disabled={busy !== null || pending.length === 0 || locked} onClick={() => void run("templates", onCreateTemplates).then(load)}>
          {busy === "templates" ? "Learning…" : pending.length ? `Create templates (${pending.length})` : "Create templates"}
        </button>
      </div>
      {error && <p className="text-sm text-rose-600 dark:text-rose-400">{error}</p>}
      {note && <p className={`text-sm ${muted}`}>{note}</p>}
      {list.length === 0 ? (
        <p className={`py-6 text-sm ${muted}`}>Nothing waiting. All viral posts have templates.</p>
      ) : (
        <ul className="divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
          {shown.map((c) => (
            <li key={c.id}>
              <XPostCard
                handle={c.author_handle}
                name={c.author_name || undefined}
                avatarUrl={c.avatar_url}
                postedAt={c.posted_at}
                text={c.text}
                media={c.media}
                url={xPostUrl(c.author_handle, c.platform_post_id)}
                metrics={c.metrics}
                signal={viralSignal(c)}
                signalTitle={c.reasons.join(". ")}
                compact
              >
                <div className={`flex flex-wrap items-center gap-x-3 gap-y-1 text-sm ${muted}`}>
                  <button type="button" className="hover:text-zinc-950 dark:hover:text-zinc-50" disabled={busy !== null} onClick={() => void run(`d-${c.id}`, async () => (await capi.dismissCandidate(c.id), setPosts((cur) => cur?.filter((x) => x.id !== c.id) ?? null)))}>
                    Dismiss
                  </button>
                  {c.status === "pending" ? (
                    <button type="button" className="hover:text-zinc-950 dark:hover:text-zinc-50" disabled={busy !== null || locked} onClick={() => void run(`x-${c.id}`, async () => (await capi.extract(c.id), await load(), setNote("Template ready in Compose.")))}>
                      {busy === `x-${c.id}` ? "Extracting…" : "Extract template"}
                    </button>
                  ) : (
                    nameOf(c.format_id) && <span>Template: {nameOf(c.format_id)}</span>
                  )}
                  <button type="button" className="hover:text-zinc-950 dark:hover:text-zinc-50" disabled={busy !== null} onClick={() => void run(`w-${c.id}`, async () => (await growthApi().watchProfile(c.author_handle), setNote(`Watching @${c.author_handle}.`)))}>
                    Watch @{c.author_handle}
                  </button>
                  <button type="button" className="font-medium text-zinc-950 dark:text-zinc-50" disabled={busy !== null || locked} onClick={() => void run(`v-${c.id}`, async () => onVariation(await capi.variation(c.id), `Variation of @${c.author_handle}`))}>
                    {busy === `v-${c.id}` ? "Writing…" : "Write variation →"}
                  </button>
                </div>
              </XPostCard>
            </li>
          ))}
        </ul>
      )}
      {list.length > VISIBLE && (
        <button type="button" className={btnGhost} onClick={() => setShowAll((v) => !v)}>
          {showAll ? "Show fewer" : `Show ${list.length - VISIBLE} more`}
        </button>
      )}
    </div>
  );
}
