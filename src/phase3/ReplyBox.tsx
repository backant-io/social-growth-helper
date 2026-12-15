import { useCallback, useEffect, useRef, useState, type CSSProperties } from "react";
import { UnknownResultPanel } from "../components/UnknownResultPanel";
import { listen } from "../lib/api";
import { p3 } from "./api";
import { enqueueGeneration } from "./genQueue";
import { bundleForMode, charInfo, modeOfBundle, publishLine, type ComposeMode } from "./logic";
import type { DraftView, QueueItem } from "./types";
import { muted, Notice } from "./ui";

interface Props {
  item: QueueItem;
  /** False while no reply model is assigned: the box stays editable but nothing is generated. */
  canDraft: boolean;
  onDismiss: (reason: string) => void;
  onChanged: () => void;
  /** "quote" publishes the text as a quote post of the original; "reply" (default) posts it under the post. */
  mode?: ComposeMode;
  onModeChange?: (mode: ComposeMode) => void;
  /** Opens the draft for posts outside the Scout queue (First hour). Defaults to the Scout evaluation's draft. */
  openDraft?: () => Promise<DraftView>;
  /** False leaves the box empty until the user asks for a draft. */
  autoDraft?: boolean;
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The reply that sits under a post card: pre-filled, editable in place, one control for a fresh version. */
export function ReplyBox({ item, canDraft, onDismiss, onChanged, mode = "reply", onModeChange, openDraft, autoDraft = true }: Props) {
  const evalId = item.evaluation_id;
  const openRef = useRef(openDraft);
  openRef.current = openDraft;
  const open = useCallback(() => (openRef.current ? openRef.current() : p3.draftOpen(evalId)), [evalId]);
  const [draft, setDraft] = useState<DraftView | null>(null);
  const [text, setText] = useState(item.draft_text ?? "");
  const [generating, setGenerating] = useState(false);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [warnings, setWarnings] = useState<string[]>([]);
  const [near, setNear] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const started = useRef(false);
  const dirty = useRef(false);

  useEffect(() => {
    const el = root.current;
    if (!el || near) return;
    if (typeof IntersectionObserver === "undefined") {
      setNear(true);
      return;
    }
    const io = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && setNear(true), { rootMargin: "500px" });
    io.observe(el);
    return () => io.disconnect();
  }, [near]);

  const fresh = useCallback(
    async (d: DraftView, instruction: string | null) => {
      setGenerating(true);
      setError(null);
      try {
        const known = new Set(d.variants.map((v) => v.id));
        let updated = await enqueueGeneration(() => p3.draftGenerate(d.id, instruction, null));
        const added = updated.variants.find((v) => !known.has(v.id));
        if (added && updated.edited_text !== added.text) updated = await p3.draftSelectVariant(updated.id, added.id);
        setDraft(updated);
        setText(updated.edited_text);
        dirty.current = false;
        setWarnings([]);
      } catch (e) {
        setError(message(e));
      } finally {
        setGenerating(false);
      }
    },
    [],
  );

  useEffect(() => {
    if (!near || started.current) return;
    started.current = true;
    void (async () => {
      try {
        const d = await open();
        setDraft(d);
        const existing = (d.edited_text || item.draft_text || "").trim();
        if (existing) {
          setText(d.edited_text || item.draft_text || "");
        } else if (d.variants.length > 0) {
          const v = await p3.draftSelectVariant(d.id, d.variants[0].id);
          setDraft(v);
          setText(v.edited_text);
        } else if (canDraft && autoDraft) {
          await fresh(d, null);
        }
      } catch (e) {
        setError(message(e));
      }
    })();
  }, [near, open, item.draft_text, canDraft, autoDraft, fresh]);

  useEffect(() => {
    const off = listen<{ draft_id: string }>("publish:update", (payload) => {
      if (!draft || payload.draft_id !== draft.id) return;
      void p3
        .draftGet(draft.id)
        .then((d) => {
          setDraft(d);
          setSending(d.status === "queued_for_publish" || d.status === "publishing");
          onChanged();
        })
        .catch(() => undefined);
    });
    return () => void off.then((f) => f());
  }, [draft, onChanged]);

  const modeApplied = useRef<ComposeMode>("reply");
  useEffect(() => {
    if (!draft || draft.status === "published" || draft.status === "unconfirmed" || draft.status === "queued_for_publish" || draft.status === "publishing") return;
    const current = modeOfBundle(draft.actions);
    if (current === mode) {
      modeApplied.current = mode;
      return;
    }
    if (modeApplied.current === mode) return;
    modeApplied.current = mode;
    void (async () => {
      try {
        const switched = await p3.draftSetActions(draft.id, bundleForMode(mode));
        setDraft(switched);
      } catch (e) {
        setError(message(e));
        modeApplied.current = current;
        onModeChange?.(current);
      }
    })();
  }, [mode, draft, onModeChange]);

  const regenerate = async () => {
    const d = draft ?? (await open().catch(() => null));
    if (d) await fresh(d, "regenerate");
  };

  const save = () => {
    if (!draft || !dirty.current) return;
    dirty.current = false;
    void p3.draftSaveEdit(draft.id, text).then(setDraft).catch(() => undefined);
  };

  const send = async () => {
    const body = text.trim();
    if (!body) return;
    setError(null);
    setSending(true);
    try {
      const d = draft ?? (await open());
      if (modeOfBundle(d.actions) !== mode) await p3.draftSetActions(d.id, bundleForMode(mode));
      const saved = await p3.draftSaveEdit(d.id, body);
      setDraft(saved);
      const found = await p3.draftCheck(d.id);
      setWarnings(found);
      if (charInfo(body).over) {
        setSending(false);
        return;
      }
      await p3.publishDraft(d.id, body);
      const after = await p3.draftGet(d.id);
      setDraft(after);
      if (after.status !== "queued_for_publish" && after.status !== "publishing") setSending(false);
      onChanged();
    } catch (e) {
      setError(message(e));
      setSending(false);
    }
  };

  const decided = async (draftId: string, answer: "on_x" | "not_on_x") => {
    const after = await p3.draftGet(draftId);
    setDraft(after);
    onChanged();
    if (answer === "not_on_x" && undecided) await send();
  };

  const status = draft?.status ?? item.draft_status;
  const sent = status === "published";
  const busy = sending || status === "queued_for_publish" || status === "publishing";
  const info = charInfo(text);
  const undecided = status === "unconfirmed";
  const unknown = draft?.unknown_result ?? null;
  const line = publishLine(status, draft ? draft.error_message : item.draft_error);
  const url = draft?.published_url ?? item.draft_published_url;

  const quoting = mode === "quote";
  const noun = quoting ? "quote" : "reply";

  const near280 = info.count > 240;

  return (
    <div ref={root} className="space-y-2">
      <label htmlFor={`reply-${evalId}`} className="sr-only">
        Your {noun}
      </label>
      <div className={`rounded-2xl border bg-white px-3.5 pt-2.5 pb-2 transition-colors focus-within:border-zinc-900 dark:bg-zinc-950 dark:focus-within:border-zinc-100 ${info.over ? "border-rose-500" : "border-zinc-200 dark:border-zinc-800"}`}>
        <textarea
          id={`reply-${evalId}`}
          rows={2}
          value={text}
          disabled={busy || sent || undecided}
          placeholder={generating ? `Writing a ${noun} in your voice...` : canDraft ? (quoting ? "Add a comment" : "Post your reply") : `Post your ${noun}, or assign a reply model in Settings to draft one.`}
          onChange={(e) => {
            dirty.current = true;
            setText(e.target.value);
          }}
          onBlur={save}
          className="block w-full resize-none bg-transparent text-[15px] leading-[1.35] outline-none placeholder:text-zinc-500 disabled:opacity-70"
          style={{ fieldSizing: "content", minHeight: "2.75rem" } as CSSProperties}
        />
        <div className="mt-1 flex items-center justify-between gap-2">
          <div className="flex items-center gap-1">
            {!sent && (
              <button
                type="button"
                onClick={() => void regenerate()}
                disabled={generating || busy || undecided || !canDraft}
                aria-label={`Write a new ${noun}`}
                title={canDraft ? `Write a new ${noun}` : "Assign a reply model in Settings"}
                className="rounded-full p-1.5 text-zinc-500 transition-colors hover:bg-zinc-100 hover:text-zinc-950 disabled:opacity-40 dark:hover:bg-zinc-800 dark:hover:text-zinc-50"
              >
                <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" className={generating ? "animate-spin" : ""} aria-hidden="true">
                  <path d="M20 12a8 8 0 1 1-2.5-5.8" />
                  <path d="M20 4v5h-5" />
                </svg>
              </button>
            )}
            {!sent && quoting && onModeChange && (
              <button type="button" data-testid="quote-cancel" onClick={() => onModeChange("reply")} disabled={busy || undecided} className="rounded-full px-2.5 py-1 text-xs font-medium text-zinc-600 transition-colors hover:bg-zinc-100 hover:text-zinc-950 disabled:opacity-40 dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-zinc-50">
                Reply instead
              </button>
            )}
            {!sent && (
              <button
                type="button"
                onClick={() => onDismiss("other")}
                aria-label="Skip this post"
                title="Skip this post"
                className="rounded-full p-1.5 text-zinc-500 transition-colors hover:bg-zinc-100 hover:text-zinc-950 dark:hover:bg-zinc-800 dark:hover:text-zinc-50"
              >
                <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" aria-hidden="true">
                  <path d="M6 6l12 12M18 6 6 18" />
                </svg>
              </button>
            )}
          </div>
          <div className="flex items-center gap-3">
            {near280 && <span className={`text-xs tabular-nums ${info.over ? "text-rose-600 dark:text-rose-400" : muted}`}>{280 - info.count}</span>}
            <button type="button" className="rounded-full bg-zinc-950 px-4 py-1.5 text-sm font-bold text-white transition-opacity hover:opacity-90 disabled:opacity-40 dark:bg-zinc-50 dark:text-zinc-950" disabled={busy || sent || undecided || generating || !text.trim() || info.over} onClick={() => void send()}>
              {sent ? "Sent" : busy ? "Sending" : quoting ? "Quote" : "Reply"}
            </button>
          </div>
        </div>
      </div>

      {warnings.length > 0 && <Notice tone="warn">{warnings.join(" ")}</Notice>}
      {error && <Notice tone="error">{error}</Notice>}
      {line && line.action && (
        <div className="flex items-center gap-3 text-sm">
          <span className={muted}>{line.reason ? `${line.text}: ${line.reason}` : line.text}</span>
          <button type="button" data-testid="publish-retry" className="rounded-full border border-zinc-300 px-3 py-1 text-xs font-bold hover:bg-zinc-100 disabled:opacity-40 dark:border-zinc-700 dark:hover:bg-zinc-800" disabled={busy || generating || !text.trim() || info.over} onClick={() => void send()}>
            {line.action}
          </button>
        </div>
      )}
      {unknown && draft && <UnknownResultPanel result={unknown} draftId={draft.id} onDecided={(answer) => decided(draft.id, answer)} />}
      {line && !line.action && !sent && !unknown && (
        <p aria-live="polite" className={`text-sm ${muted}`}>
          {line.text}
        </p>
      )}
      {sent && (
        <p className={`text-sm ${muted}`}>
          Posted{line?.reason ? `. ${line.reason}` : ""}{" "}
          {url && (
            <a href={url} target="_blank" rel="noreferrer" className="underline">
              View on X
            </a>
          )}
        </p>
      )}
    </div>
  );
}
