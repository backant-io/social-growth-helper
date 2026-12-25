import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from "react";
import { btn, btnGhost, btnPrimary, field, LoadingBlock, muted } from "../../components/ui";
import { inTauri, listen } from "../../lib/api";
import { ASSIST_LABELS } from "../../lib/contentAssist";
import { canQueue, canSave, formatThreadDelay, MAX_THREAD_DELAY_SEC, percent, templateBody } from "../../lib/creator";
import { creatorApi } from "../../lib/creatorApi";
import type { AssistKind, CreatorSettings, FormatBlueprint, FormatRecord, FormatSort, OgcDraft, PostQueueItem, SavedComposeDraft } from "../../lib/types";
import { BestTimePanel } from "./BestTimePanel";
import { DraftRow } from "./DraftRow";
import { TemplateMenu } from "./TemplateMenu";
import { FormatEditor } from "./FormatEditor";
import { QueuePanel } from "./QueuePanel";
import { SavedDraftsPanel } from "./SavedDraftsPanel";
import { useDrafts } from "./useDrafts";

export type ComposeRequest = { kind: "batch"; drafts: OgcDraft[]; label: string } | { kind: "template"; formatId: string } | { kind: "saves" } | { kind: "queue" };

const STORE = "creator.compose";
const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

interface Saved {
  formatId: string | null;
  topic: string;
  batchIds: string[];
  label: string | null;
  step: "pick" | "batch";
}

function loadSaved(): Saved {
  try {
    const raw = typeof localStorage !== "undefined" ? localStorage.getItem(STORE) : null;
    if (raw) return { formatId: null, topic: "", batchIds: [], label: null, step: "pick", ...JSON.parse(raw) };
  } catch {
    /* corrupt or unavailable storage starts fresh */
  }
  return { formatId: null, topic: "", batchIds: [], label: null, step: "pick" };
}

/** Untouched variants are cleared on a new batch; anything the user edited moves to Saved drafts. */
export function untouched(d: OgcDraft): boolean {
  return d.status === "variant" && d.edit_distance === 0;
}

export function templateStat(f: Pick<FormatRecord, "personal_win_rate" | "observed_win_rate" | "observation_count">): string {
  if (f.personal_win_rate != null) return `${percent(f.personal_win_rate)} worked · ${f.observation_count}x`;
  if (f.observed_win_rate != null) return `${percent(f.observed_win_rate)} from viral posts · ${f.observation_count}x`;
  return `New · ${f.observation_count}x`;
}

interface Props {
  locked: boolean;
  pendingPosts: number;
  refreshKey?: number;
  request: ComposeRequest | null;
  onRequestHandled: () => void;
  onFindViral: () => void;
  onCreateTemplates: () => void;
  onWatchReplies: () => void;
  onWriteIdle?: (idle: boolean) => void;
  onHomeChanged?: () => void;
}

export function ComposeView({ locked, pendingPosts, refreshKey = 0, request, onRequestHandled, onFindViral, onCreateTemplates, onWatchReplies, onWriteIdle, onHomeChanged }: Props) {
  const capi = creatorApi();
  const [saved, setSaved] = useState<Saved>(loadSaved);
  const [sort, setSort] = useState<FormatSort>("working");
  const [archived, setArchived] = useState(false);
  const [formats, setFormats] = useState<FormatRecord[] | null>(null);
  const { drafts, setDrafts, loadDrafts } = useDrafts(capi);
  const [queue, setQueue] = useState<PostQueueItem[]>([]);
  const [saves, setSaves] = useState<SavedComposeDraft[]>([]);
  const [settings, setSettings] = useState<CreatorSettings>({ similarity_threshold: 0.5, max_chars: 280, thread_delay_sec: 60 });
  const [busy, setBusy] = useState<string | null>(null);
  const [genError, setGenError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pendingSwitch, setPendingSwitch] = useState<string | null>(null);
  const [editing, setEditing] = useState<FormatRecord | "new" | null>(null);
  const [savesOpen, setSavesOpen] = useState(false);
  const draftsRef = useRef(drafts);
  draftsRef.current = drafts;
  const topicRef = useRef<HTMLInputElement>(null);

  const update = useCallback((patch: Partial<Saved>) => {
    setSaved((cur) => {
      const next = { ...cur, ...patch };
      try {
        localStorage.setItem(STORE, JSON.stringify(next));
      } catch {
        /* storage is a convenience */
      }
      onWriteIdle?.(next.step !== "batch" || next.batchIds.length === 0);
      return next;
    });
  }, [onWriteIdle]);

  const loadFormats = useCallback(async () => setFormats(await capi.formats(sort, archived)), [capi, sort, archived]);

  useEffect(() => {
    loadFormats().catch((e) => setError(message(e)));
  }, [loadFormats, refreshKey]);

  useEffect(() => {
    const loadPosts = async () => {
      const [, q, sv] = await Promise.all([loadDrafts(), capi.queueList(), capi.savesList()]);
      setQueue(q);
      setSaves(sv);
    };
    loadPosts().catch((e) => setError(message(e)));
    capi.settings().then(setSettings).catch((e) => setError(message(e)));
    const off = listen("publish:update", () => void loadPosts().catch((e) => setError(message(e))));
    return () => void off.then((stop) => stop());
  }, [capi, loadDrafts]);

  const refreshQueue = useCallback(() => {
    capi.queueList().then(setQueue).catch((e) => setError(message(e)));
    onHomeChanged?.();
  }, [capi, onHomeChanged]);

  const refreshSaves = useCallback(() => {
    capi.savesList().then(setSaves).catch((e) => setError(message(e)));
    onHomeChanged?.();
  }, [capi, onHomeChanged]);

  useEffect(() => {
    if (!request) return;
    if (request.kind === "batch") {
      setDrafts((cur) => [...request.drafts, ...cur.filter((d) => !request.drafts.some((x) => x.id === d.id))]);
      update({ batchIds: request.drafts.map((d) => d.id), label: request.label, step: "batch", formatId: request.drafts[0]?.viral_format_id ?? saved.formatId });
    } else if (request.kind === "template") {
      update({ formatId: request.formatId, step: "pick" });
    } else if (request.kind === "saves") {
      setSavesOpen(true);
    } else {
      document.getElementById("creator-queue")?.scrollIntoView({ block: "nearest" });
    }
    onRequestHandled();
  }, [request, onRequestHandled, update, saved.formatId, setDrafts]);

  useEffect(() => {
    if (!inTauri()) return;
    let off: (() => void) | undefined;
    let gone = false;
    import("@tauri-apps/api/webview").then(async ({ getCurrentWebview }) => {
      const un = await getCurrentWebview().onDragDropEvent(async (event) => {
        if (event.payload.type !== "drop") return;
        const ratio = window.devicePixelRatio || 1;
        const el = document.elementFromPoint(event.payload.position.x / ratio, event.payload.position.y / ratio);
        const id = el?.closest("[data-draft-id]")?.getAttribute("data-draft-id");
        const target = draftsRef.current.find((d) => d.id === id);
        if (!target) return;
        try {
          const updated = await capi.setMedia(target.id, [...target.media_paths, ...event.payload.paths]);
          setDrafts((cur) => cur.map((d) => (d.id === updated.id ? updated : d)));
        } catch (e) {
          setError(message(e));
        }
      });
      if (gone) un();
      else off = un;
    });
    return () => {
      gone = true;
      off?.();
    };
  }, [capi, setDrafts]);

  const batch = saved.batchIds.map((id) => drafts.find((d) => d.id === id)).filter((d): d is OgcDraft => !!d && d.status !== "discarded");
  const selected = formats?.find((f) => f.id === saved.formatId) ?? null;
  const batchEdited = batch.some((d) => !untouched(d) && d.status !== "published");
  const savedIds = new Set(saves.map((s) => s.draft_id));

  const clearUntouched = async (list: OgcDraft[]) => {
    const gone = list.filter(untouched);
    await Promise.all(gone.map((d) => capi.discard(d.id)));
    setDrafts((cur) => cur.filter((d) => !gone.some((g) => g.id === d.id)));
  };

  /** Edited drafts leave the active batch and land in Saved drafts (local DB). */
  const parkEdited = async (list: OgcDraft[]) => {
    const keep = list.filter((d) => !untouched(d) && d.edited_text.trim() && canSave(d.status));
    await Promise.all(keep.map((d) => capi.draftSave(d.id, saved.formatId ?? d.viral_format_id, saved.topic)));
    if (keep.length) refreshSaves();
  };

  const choose = (id: string) => {
    if (id === saved.formatId) return;
    if (batch.length > 0 && batchEdited) {
      setPendingSwitch(id);
      return;
    }
    void (async () => {
      await parkEdited(batch);
      await clearUntouched(batch);
      update({ formatId: id, batchIds: [], label: null, step: "pick" });
      setGenError(null);
    })();
  };

  const replace = async () => {
    if (!pendingSwitch) return;
    await parkEdited(batch);
    await clearUntouched(batch);
    update({ formatId: pendingSwitch, batchIds: [], label: null, step: "pick" });
    setPendingSwitch(null);
  };

  const applyGenerated = async (g: Awaited<ReturnType<typeof capi.generate>>, label: string | null) => {
    await parkEdited(batch);
    await clearUntouched(batch);
    setDrafts((cur) => [...g.drafts, ...cur]);
    update({ batchIds: g.drafts.map((d) => d.id), label, step: "batch" });
  };

  const generate = async () => {
    if (!selected) return;
    setBusy("generate");
    setGenError(null);
    try {
      const g = await capi.generate(selected.id, saved.topic);
      await applyGenerated(g, null);
    } catch {
      setGenError("Couldn't generate examples.");
    } finally {
      setBusy(null);
    }
  };

  /** Template-first Content AI helpers: fill editable drafts only. Never posts. */
  const assist = async (kind: AssistKind, draftText?: string) => {
    if (!selected) return;
    setBusy(kind);
    setGenError(null);
    try {
      const g = await capi.assist(selected.id, kind, saved.topic, draftText ?? null);
      await applyGenerated(g, ASSIST_LABELS[kind]);
    } catch {
      setGenError(`Couldn't write ${ASSIST_LABELS[kind].toLowerCase()}.`);
    } finally {
      setBusy(null);
    }
  };

  const startBlank = async () => {
    setBusy("blank");
    try {
      const d = await capi.createBlank(selected?.id ?? null, "");
      setDrafts((cur) => [d, ...cur]);
      update({ batchIds: [d.id], label: null, step: "batch" });
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(null);
    }
  };

  const saveFormat = async (bp: FormatBlueprint) => {
    const f = editing && editing !== "new" ? await capi.updateFormat(editing.id, bp) : await capi.createFormat(bp);
    await loadFormats();
    update({ formatId: f.id });
  };

  const onListKey = (e: KeyboardEvent<HTMLUListElement>) => {
    if (!formats?.length) return;
    const i = Math.max(0, formats.findIndex((f) => f.id === saved.formatId));
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const next = formats[Math.min(formats.length - 1, Math.max(0, i + (e.key === "ArrowDown" ? 1 : -1)))];
      choose(next.id);
      setTimeout(() => document.getElementById(`tpl-${next.id}`)?.focus(), 0);
    } else if (e.key === "Enter") {
      e.preventDefault();
      topicRef.current?.focus();
    }
  };

  const changed = (u: OgcDraft) => setDrafts((cur) => cur.map((x) => (x.id === u.id ? u : x)));
  const removed = (id: string) => {
    setDrafts((cur) => cur.filter((x) => x.id !== id));
    setQueue((cur) => cur.filter((q) => q.draft_id !== id));
    setSaves((cur) => cur.filter((s) => s.draft_id !== id));
  };
  const saveThreadDelay = async (sec: number) => {
    const next = Math.max(0, Math.min(MAX_THREAD_DELAY_SEC, Math.floor(sec)));
    setSettings((s) => ({ ...s, thread_delay_sec: next }));
    try {
      setSettings(await capi.saveSettings({ ...(await capi.settings()), thread_delay_sec: next }));
    } catch (e) {
      setError(message(e));
    }
  };
  const queueAsThread = async () => {
    const ids = batch.filter((d) => canQueue(d.status) && d.edited_text.trim()).map((d) => d.id);
    if (ids.length < 2) return;
    setBusy("thread");
    setError(null);
    try {
      await capi.queueAddThread(ids);
      setQueue(await capi.queueList());
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(null);
    }
  };
  const threadable = batch.filter((d) => canQueue(d.status) && d.edited_text.trim()).length >= 2;
  const queuedIds = new Set(queue.map((q) => q.draft_id));
  const onSaveClick = () => {
    refreshSaves();
  };
  const resumeSaved = (item: SavedComposeDraft) => {
    setDrafts((cur) => {
      const rest = cur.filter((d) => d.id !== item.draft.id);
      return [item.draft, ...rest];
    });
    update({
      batchIds: [item.draft_id],
      formatId: item.format_id ?? item.draft.viral_format_id ?? saved.formatId,
      topic: item.topic || saved.topic,
      label: null,
      step: "batch",
    });
  };
  const row = (d: OgcDraft) => (
    <DraftRow
      key={d.id}
      draft={d}
      threshold={settings.similarity_threshold}
      maxChars={settings.max_chars}
      locked={locked}
      assistBusy={busy === "rewrite"}
      queued={queuedIds.has(d.id)}
      saved={savedIds.has(d.id)}
      saveContext={{ formatId: saved.formatId, topic: saved.topic }}
      onChanged={changed}
      onRemoved={removed}
      onQueued={refreshQueue}
      onSaved={onSaveClick}
      onWatchReplies={onWatchReplies}
      onRewrite={selected ? (text) => void assist("rewrite", text) : undefined}
    />
  );
  const threadControls = (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2 text-sm" aria-label="Thread delay">
      <label className="flex items-center gap-2">
        <span className={`${muted} whitespace-nowrap`}>Thread gap</span>
        <input
          type="number"
          min={0}
          max={MAX_THREAD_DELAY_SEC}
          step={15}
          className={`${field} w-20`}
          value={settings.thread_delay_sec}
          disabled={busy !== null}
          aria-label="Seconds between thread posts"
          onChange={(e) => setSettings((s) => ({ ...s, thread_delay_sec: Number(e.target.value) }))}
          onBlur={() => void saveThreadDelay(settings.thread_delay_sec)}
        />
        <span className={muted}>{formatThreadDelay(settings.thread_delay_sec)}</span>
      </label>
      {threadable && (
        <button type="button" className={`${muted} underline-offset-2 hover:underline disabled:opacity-40`} disabled={busy !== null || locked} title="Spaces later parts by the gap. Each still needs Post confirm." onClick={() => void queueAsThread()}>
          {busy === "thread" ? "Queuing…" : "Queue as thread"}
        </button>
      )}
    </div>
  );
  const queueBlock = (
    <div id="creator-queue" className="space-y-3">
      {threadControls}
      <QueuePanel items={queue} locked={locked} onChanged={setQueue} onDraftChanged={changed} />
    </div>
  );
  const bestTimeBlock = <BestTimePanel />;
  const savesBlock = <SavedDraftsPanel items={saves} onChanged={setSaves} onResume={resumeSaved} open={savesOpen} onOpenChange={setSavesOpen} />;
  const afterWriting = (
    <div className="space-y-4 pt-1">
      {savesBlock}
      {queueBlock}
      {bestTimeBlock}
    </div>
  );

  if (!formats) return <LoadingBlock label="Loading templates" />;

  if (saved.step === "batch" && batch.length > 0) {
    return (
      <div className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3 text-sm">
          <span className="min-w-0 truncate">
            <button type="button" className="underline-offset-2 hover:underline" onClick={() => update({ step: "pick" })}>
              ← {saved.label ? "Back" : "Change template"}
            </button>
            <span className={muted}>
              {" · "}
              {saved.label ?? selected?.name ?? "Blank post"}
              {!saved.label && saved.topic ? ` · “${saved.topic}”` : ""}
            </span>
          </span>
          {selected && (
            <span className={`flex flex-wrap items-center gap-x-3 gap-y-1 text-sm ${muted}`}>
              {!saved.label && (
                <button type="button" className="font-medium text-zinc-950 underline-offset-2 hover:underline disabled:opacity-40 dark:text-zinc-50" disabled={busy !== null || locked} onClick={() => void generate()}>
                  {busy === "generate" ? "Writing…" : "↻ 3 more"}
                </button>
              )}
              <button type="button" className="underline-offset-2 hover:underline disabled:opacity-40" disabled={busy !== null || locked} onClick={() => void assist("hooks")}>
                {busy === "hooks" ? "Writing hooks…" : ASSIST_LABELS.hooks}
              </button>
              <button type="button" className="underline-offset-2 hover:underline disabled:opacity-40" disabled={busy !== null || locked} onClick={() => void assist("thread_outline")}>
                {busy === "thread_outline" ? "Writing outline…" : ASSIST_LABELS.thread_outline}
              </button>
            </span>
          )}
        </div>
        {genError && (
          <p className={`text-sm ${muted}`}>
            {genError}{" "}
            <button type="button" className="underline" onClick={() => void generate()}>
              Retry
            </button>
          </p>
        )}
        {error && <p className="text-sm text-rose-600 dark:text-rose-400">{error}</p>}
        <div className="divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800" aria-label="Drafts">
          {batch.map(row)}
        </div>
        {afterWriting}
      </div>
    );
  }

  if (formats.length === 0 && !archived) {
    return pendingPosts > 0 ? (
      <div className="space-y-3">
        <p className="text-sm font-medium">{`${pendingPosts} viral ${pendingPosts === 1 ? "post" : "posts"} ready to learn from`}</p>
        <p className={`text-sm ${muted}`}>Turn them into templates, then write your own in their shape.</p>
        <button type="button" className={btnPrimary} onClick={onCreateTemplates}>
          Create templates ({pendingPosts})
        </button>
      </div>
    ) : (
      <>
        <div className="space-y-3">
          <p className="text-sm font-medium">No templates yet</p>
          <p className={`text-sm ${muted}`}>Search posts, run Scout, or scan Library to turn viral formats into templates.</p>
          <div className="flex flex-wrap items-center gap-2">
            <button type="button" className={btnPrimary} onClick={onFindViral}>
              Find viral formats
            </button>
            <button type="button" className={btnGhost} onClick={() => setEditing("new")}>
              Write a template
            </button>
          </div>
        </div>
        {editing && <FormatEditor format={editing === "new" ? null : editing} onSave={saveFormat} onClose={() => setEditing(null)} />}
      </>
    );
  }

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3 text-sm">
        <div role="group" aria-label="Sort templates" className={`flex items-center gap-1 ${muted}`}>
          {(
            [
              ["working", "Working"],
              ["rising", "Rising"],
              ["recent", "New"],
            ] as const
          ).map(([value, label], i) => (
            <span key={value} className="flex items-center gap-1">
              {i > 0 && <span aria-hidden="true">·</span>}
              <button type="button" className={sort === value ? "font-medium text-zinc-950 dark:text-zinc-50" : "hover:text-zinc-950 dark:hover:text-zinc-50"} aria-pressed={sort === value} onClick={() => setSort(value)}>
                {label}
              </button>
            </span>
          ))}
        </div>
        <div className={`flex items-center gap-3 text-sm ${muted}`}>
          <button type="button" className={archived ? "font-medium text-zinc-950 dark:text-zinc-50" : "hover:text-zinc-950 dark:hover:text-zinc-50"} aria-pressed={archived} onClick={() => setArchived((v) => !v)}>
            {archived ? "Hide archived" : "Show archived"}
          </button>
          <button type="button" className="hover:text-zinc-950 dark:hover:text-zinc-50" onClick={() => setEditing("new")}>
            + New
          </button>
        </div>
      </div>

      {pendingSwitch && (
        <p className="flex flex-wrap items-center gap-2 text-sm">
          <span className={muted}>Replace the examples? Edited drafts are saved.</span>
          <button type="button" className={btn} onClick={() => void replace()}>
            Replace
          </button>
          <button type="button" className={btnGhost} onClick={() => setPendingSwitch(null)}>
            Keep
          </button>
        </p>
      )}
      {error && <p className="text-sm text-rose-600 dark:text-rose-400">{error}</p>}

      <ul id="creator-templates" role="radiogroup" aria-label="Templates" onKeyDown={onListKey} className="divide-y divide-zinc-200 border-y border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
        {formats.map((f) => {
          const on = f.id === saved.formatId;
          return (
            <li key={f.id} className={`relative py-4 pl-4 ${on ? "border-l-2 border-zinc-950 dark:border-zinc-100" : "border-l-2 border-transparent"}`}>
              <div className="flex items-start justify-between gap-3">
                <button
                  id={`tpl-${f.id}`}
                  type="button"
                  role="radio"
                  aria-checked={on}
                  tabIndex={on || (!saved.formatId && f === formats[0]) ? 0 : -1}
                  onClick={() => choose(f.id)}
                  className="flex min-w-0 flex-1 items-start gap-2.5 text-left"
                  title={`Seen ${f.observation_count}x · ${f.recent_sightings} recently`}
                >
                  <span aria-hidden="true" className="mt-0.5 text-xs">
                    {on ? "●" : "○"}
                  </span>
                  <span className="min-w-0">
                    <span className={`block text-sm font-medium ${on ? "" : "text-zinc-600 dark:text-zinc-400"}`}>{f.name}</span>
                    <span className={`mt-0.5 block text-xs ${muted}`}>{f.hook_formula}</span>
                  </span>
                </button>
                <span className="flex shrink-0 items-center gap-2">
                  <span className={`text-[11px] ${muted}`}>{templateStat(f)}</span>
                  <TemplateMenu
                    format={f}
                    onEdit={() => setEditing(f)}
                    onArchive={() => void capi.setFormatStatus(f.id, f.status === "archived" ? "active" : "archived").then(loadFormats).catch((e) => setError(message(e)))}
                  />
                </span>
              </div>
              {on && (
                <div className="mt-4 space-y-3 pl-6">
                  <p className="text-[15px] leading-[1.45] whitespace-pre-wrap">{templateBody(f)}</p>
                  <form
                    className="flex flex-wrap items-center gap-2"
                    onSubmit={(e) => {
                      e.preventDefault();
                      void generate();
                    }}
                  >
                    <label className="min-w-56 flex-1">
                      <span className="sr-only">Topic</span>
                      <input
                        ref={topicRef}
                        value={saved.topic}
                        maxLength={300}
                        onChange={(e) => update({ topic: e.target.value })}
                        onKeyDown={(e) => {
                          if (e.key === "Escape") document.getElementById(`tpl-${f.id}`)?.focus();
                        }}
                        placeholder="Leave blank to use your topics"
                        className="w-full rounded-lg border border-zinc-300 bg-transparent px-3 py-1.5 text-sm placeholder:text-zinc-400 focus:border-zinc-900 focus:outline-none dark:border-zinc-700 dark:focus:border-zinc-100"
                      />
                    </label>
                    <button type="submit" className={btnPrimary} disabled={busy !== null || locked}>
                      {busy === "generate" ? "Writing 3 examples…" : "Generate 3 examples"}
                    </button>
                    <button type="button" className={btnGhost} disabled={busy !== null} onClick={() => void startBlank()}>
                      Start blank
                    </button>
                  </form>
                  <p className={`flex flex-wrap items-center gap-x-3 gap-y-1 text-sm ${muted}`}>
                    <button type="button" className="underline-offset-2 hover:underline disabled:opacity-40" disabled={busy !== null || locked} onClick={() => void assist("hooks")}>
                      {busy === "hooks" ? "Writing hooks…" : ASSIST_LABELS.hooks}
                    </button>
                    <span aria-hidden="true">·</span>
                    <button type="button" className="underline-offset-2 hover:underline disabled:opacity-40" disabled={busy !== null || locked} onClick={() => void assist("thread_outline")}>
                      {busy === "thread_outline" ? "Writing outline…" : ASSIST_LABELS.thread_outline}
                    </button>
                  </p>
                  {genError && (
                    <p className={`text-sm ${muted}`}>
                      {genError}{" "}
                      <button type="button" className="underline" onClick={() => void generate()}>
                        Retry
                      </button>
                    </p>
                  )}
                  {batch.length > 0 && (
                    <button type="button" className={btnGhost} onClick={() => update({ step: "batch" })}>
                      Back to {batch.length} {batch.length === 1 ? "draft" : "examples"} →
                    </button>
                  )}
                </div>
              )}
            </li>
          );
        })}
      </ul>

      {afterWriting}

      {editing && <FormatEditor format={editing === "new" ? null : editing} onSave={saveFormat} onClose={() => setEditing(null)} />}
    </div>
  );
}
