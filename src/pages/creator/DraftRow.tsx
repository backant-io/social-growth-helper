import { useEffect, useRef, useState, type CSSProperties } from "react";
import { ASSIST_LABELS } from "../../lib/contentAssist";
import { composeQualityFlags } from "../../lib/composeQuality";
import { COMPOSE_EMOJI, insertAtCaret } from "../../lib/composeEmoji";
import { canEdit, canQueue, canSave, hasPlaceholders, mediaChipLabel, parsePaths, postConfirmMediaLine, postLength, similarityNote } from "../../lib/creator";
import { pickComposeMediaFiles } from "../../lib/pickComposeMedia";
import { offlineActionHint, useOnlineStatus } from "../../lib/errors";
import { creatorApi } from "../../lib/creatorApi";
import { publishOwnPost } from "../../lib/publishOwnPost";
import type { OgcDraft } from "../../lib/types";
import { btn, btnPrimary, field, Modal, muted } from "../../components/ui";

interface Props {
  draft: OgcDraft;
  threshold: number;
  maxChars: number;
  locked: boolean;
  assistBusy?: boolean;
  queued?: boolean;
  saved?: boolean;
  /** Template + topic context stored with an explicit Save. */
  saveContext?: { formatId: string | null; topic: string };
  onChanged: (d: OgcDraft) => void;
  onRemoved: (id: string) => void;
  onQueued?: () => void;
  onSaved?: () => void;
  onWatchReplies?: () => void;
  /** Edit-and-post assist: fills new editable drafts; never posts without confirm. */
  onRewrite?: (text: string) => void;
}

const iconBtn = "rounded-full p-1.5 text-zinc-500 transition-colors hover:bg-zinc-100 hover:text-zinc-950 disabled:opacity-40 dark:hover:bg-zinc-800 dark:hover:text-zinc-50";

/** The calm outcome line under a draft: a short fact, at most one action (design 5.7). */
export function outcomeLine(d: Pick<OgcDraft, "status" | "error_message">): { text: string; detail?: string; action?: "again" | "retry" } | null {
  switch (d.status) {
    case "publishing":
      return { text: "Checking…" };
    case "unconfirmed":
      return { text: "Not confirmed yet", detail: "Check your X profile to see if it went out.", action: "again" };
    case "failed":
      return { text: "Didn't post", action: "retry" };
    default:
      return null;
  }
}

/** One draft in the batch, in Scout's reply-box grammar: borderless text, icon actions, one high-contrast Post. */
export function DraftRow({
  draft,
  threshold,
  maxChars,
  locked,
  assistBusy = false,
  queued = false,
  saved = false,
  saveContext,
  onChanged,
  onRemoved,
  onQueued,
  onSaved,
  onWatchReplies,
  onRewrite,
}: Props) {
  const api = creatorApi();
  const online = useOnlineStatus();
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const [text, setText] = useState(draft.edited_text);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<OgcDraft | null>(null);
  const [mediaOpen, setMediaOpen] = useState(false);
  const [emojiOpen, setEmojiOpen] = useState(false);
  const [pathInput, setPathInput] = useState("");
  const [notice, setNotice] = useState<string | null>(null);

  useEffect(() => setText(draft.edited_text), [draft.edited_text]);

  useEffect(() => {
    if (!emojiOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setEmojiOpen(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [emojiOpen]);

  const editable = canEdit(draft.status);
  const dirty = text !== draft.edited_text;
  const length = postLength(text);
  const over = length > maxChars;
  const note = similarityNote(draft.similarity, threshold);
  const qualityFlags = composeQualityFlags(text);
  const outcome = outcomeLine(draft);

  async function run<T>(fn: () => Promise<T>): Promise<T | undefined> {
    setBusy(true);
    setError(null);
    try {
      return await fn();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      return undefined;
    } finally {
      setBusy(false);
    }
  }

  async function save(): Promise<OgcDraft | undefined> {
    const d = await run(() => api.edit(draft.id, text));
    if (d) onChanged(d);
    return d;
  }

  async function startPublish() {
    if (locked || over || !text.trim()) return;
    const saved = dirty ? await save() : draft;
    if (saved) setConfirming(saved);
  }

  async function addToQueue() {
    if (locked || over || !text.trim() || !canQueue(draft.status)) return;
    const savedDraft = dirty ? await save() : draft;
    if (!savedDraft) return;
    const ok = await run(async () => {
      await api.queueAdd(savedDraft.id, null);
      return true;
    });
    if (ok) {
      setNotice("In queue");
      onQueued?.();
    }
  }

  async function saveForLater() {
    if (locked || over || !text.trim() || !canSave(draft.status)) return;
    const savedDraft = dirty ? await save() : draft;
    if (!savedDraft) return;
    const ok = await run(async () => {
      await api.draftSave(savedDraft.id, saveContext?.formatId ?? savedDraft.viral_format_id, saveContext?.topic ?? "");
      return true;
    });
    if (ok) {
      setNotice("Saved");
      onSaved?.();
    }
  }

  async function attachPaths(paths: string[]) {
    if (!paths.length) return;
    const d = await run(() => api.setMedia(draft.id, [...draft.media_paths, ...paths]));
    if (d) {
      onChanged(d);
      setPathInput("");
      setMediaOpen(false);
    }
  }

  async function attach() {
    await attachPaths(parsePaths(pathInput));
  }

  async function chooseMediaFiles() {
    const picked = await pickComposeMediaFiles();
    await attachPaths(picked);
  }

  async function removeMedia(path: string) {
    const d = await run(() => api.setMedia(draft.id, draft.media_paths.filter((p) => p !== path)));
    if (d) onChanged(d);
  }

  function insertEmoji(glyph: string) {
    const el = textareaRef.current;
    const start = el?.selectionStart ?? text.length;
    const end = el?.selectionEnd ?? start;
    const { text: next, caret } = insertAtCaret(text, glyph, start, end);
    setText(next);
    requestAnimationFrame(() => {
      el?.focus();
      el?.setSelectionRange(caret, caret);
    });
  }

  async function confirmPublish() {
    if (!online || !confirming) return;
    const target = confirming;
    setConfirming(null);
    const result = await run(() => publishOwnPost(api, target));
    if (!result) return;
    onChanged(result.draft);
    setError(result.error);
  }

  const warnings: string[] = [];
  if (confirming) {
    if (confirming.similarity !== null && confirming.similarity >= threshold) warnings.push(`${Math.round(confirming.similarity * 100)}% overlap with the source post.`);
    if (hasPlaceholders(confirming.edited_text)) warnings.push("It still has {placeholders} to fill in.");
    warnings.push(...composeQualityFlags(confirming.edited_text));
  }

  return (
    <article className="py-4" data-draft-id={draft.id} aria-label="Draft">
      <textarea
        ref={textareaRef}
        aria-label="Post text"
        className="block w-full resize-none bg-transparent text-[15px] leading-[1.4] outline-none disabled:opacity-70"
        style={{ fieldSizing: "content", minHeight: "3rem" } as CSSProperties}
        value={text}
        disabled={!editable || busy}
        onChange={(e) => setText(e.target.value)}
        onBlur={() => {
          if (dirty && !busy && text.trim()) void save();
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
            e.preventDefault();
            void startPublish();
          }
        }}
      />

      {draft.media_paths.length > 0 && (
        <ul className="mt-2 flex flex-wrap gap-1.5 text-xs" aria-label="Attached media">
          {draft.media_paths.map((p) => (
            <li key={p} className="flex items-center gap-1 rounded-full border border-zinc-300 px-2 py-0.5 dark:border-zinc-700" title={p}>
              {mediaChipLabel(p)}
              {editable && (
                <button type="button" aria-label={`Remove ${mediaChipLabel(p)}`} className="opacity-60 hover:opacity-100" disabled={busy} onClick={() => removeMedia(p)}>
                  ×
                </button>
              )}
            </li>
          ))}
        </ul>
      )}

      {editable && note.tone === "warn" && <p className="mt-2 text-xs text-amber-600 dark:text-amber-400">{note.text}</p>}
      {editable &&
        qualityFlags.map((flag) => (
          <p key={flag} className="mt-2 text-xs text-amber-600 dark:text-amber-400">
            {flag}
          </p>
        ))}

      {mediaOpen && editable && (
        <form
          className="mt-2 flex gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            void attach();
          }}
        >
          <input aria-label="Media file path" className={`${field} font-mono text-xs`} value={pathInput} onChange={(e) => setPathInput(e.target.value)} placeholder="Paste an absolute file path" autoFocus />
          <button type="submit" className={btn} disabled={busy || !pathInput.trim()}>
            Attach
          </button>
        </form>
      )}

      {emojiOpen && editable && (
        <div
          id={`draft-emoji-${draft.id}`}
          role="listbox"
          aria-label="Emoji"
          className="mt-2 flex flex-wrap gap-0.5"
        >
          {COMPOSE_EMOJI.map((glyph) => (
            <button
              key={glyph}
              type="button"
              role="option"
              className={`${iconBtn} text-base leading-none`}
              disabled={busy}
              aria-label={`Insert ${glyph}`}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => insertEmoji(glyph)}
            >
              {glyph}
            </button>
          ))}
        </div>
      )}

      {editable && (
        <div className="mt-1 flex items-center justify-between gap-2">
          <div className="flex items-center gap-1">
            <button
              type="button"
              className={`${iconBtn} px-2.5 text-xs font-medium`}
              disabled={busy}
              title="Attach images, a GIF or video — or drop files on the draft"
              onClick={() => void chooseMediaFiles()}
            >
              + Media
            </button>
            <button
              type="button"
              className={`${iconBtn} px-2.5 text-xs font-medium`}
              disabled={busy}
              aria-expanded={emojiOpen}
              aria-controls={`draft-emoji-${draft.id}`}
              title="Insert emoji at the cursor"
              onClick={() => setEmojiOpen((v) => !v)}
            >
              Emoji
            </button>
            <button
              type="button"
              className={`${iconBtn} px-2 text-xs`}
              disabled={busy}
              onClick={() => setMediaOpen((v) => !v)}
              aria-expanded={mediaOpen}
              title="Paste an absolute file path"
            >
              Path
            </button>
            {onRewrite && (
              <button
                type="button"
                className={`${iconBtn} px-2.5 text-xs font-medium`}
                disabled={busy || assistBusy || locked || !text.trim()}
                title="Rewrite into three editable drafts. Still needs Post confirm."
                onClick={() => onRewrite(text)}
              >
                {assistBusy ? "Rewriting…" : ASSIST_LABELS.rewrite}
              </button>
            )}
            <button
              type="button"
              aria-label="Discard draft"
              title="Discard draft"
              className={iconBtn}
              disabled={busy}
              onClick={async () => {
                if (await run(async () => (await api.discard(draft.id), true))) onRemoved(draft.id);
              }}
            >
              <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" aria-hidden="true">
                <path d="M6 6l12 12M18 6 6 18" />
              </svg>
            </button>
          </div>
          <div className="flex items-center gap-3">
            {(length > 240 || over) && <span className={`text-xs tabular-nums ${over ? "text-rose-600 dark:text-rose-400" : muted}`}>{length}/{maxChars}</span>}
            {canSave(draft.status) && (
              <button
                type="button"
                className={`${muted} text-sm underline-offset-2 hover:underline disabled:opacity-40`}
                disabled={busy || locked || !text.trim() || over}
                title={saved ? "Already saved — open Saved drafts to resume" : "Save for later (still needs Post confirm to publish)"}
                onClick={() => void saveForLater()}
              >
                {saved ? "Saved" : "Save"}
              </button>
            )}
            {canQueue(draft.status) && (
              <button
                type="button"
                className={`${muted} text-sm underline-offset-2 hover:underline disabled:opacity-40`}
                disabled={busy || locked || !text.trim() || over}
                title={queued ? "Already in the queue — open Queue to reschedule" : "Add to queue (still needs Post confirm later)"}
                onClick={() => void addToQueue()}
              >
                {queued ? "Queued" : "Queue"}
              </button>
            )}
            <button
              type="button"
              className="rounded-full bg-zinc-950 px-4 py-1.5 text-sm font-bold text-white transition-opacity hover:opacity-90 disabled:opacity-40 dark:bg-zinc-50 dark:text-zinc-950"
              disabled={busy || !online || locked || !text.trim() || over}
              title={offlineActionHint(online) ?? (locked ? "Finish setup first" : undefined)}
              onClick={() => void startPublish()}
            >
              {outcome?.action === "retry" ? "Try again" : "Post"}
            </button>
          </div>
        </div>
      )}
      {notice && !error && <p className={`mt-2 text-sm ${muted}`}>{notice}</p>}

      {draft.status === "published" && (
        <p className={`mt-2 text-sm ${muted}`}>
          Posted
          {draft.published_url && (
            <>
              {" · "}
              <a className="underline" href={draft.published_url} target="_blank" rel="noreferrer">
                View on X ↗
              </a>
            </>
          )}
          {onWatchReplies && (
            <>
              {" · "}
              <button type="button" className="underline" onClick={onWatchReplies}>
                Watch replies →
              </button>
            </>
          )}
        </p>
      )}
      {outcome && draft.status !== "failed" && (
        <div className="mt-2 flex items-center justify-between gap-3 text-sm" aria-live="polite">
          <span className={muted}>
            {outcome.text}
            {outcome.detail ? `. ${outcome.detail}` : ""}
          </span>
          {outcome.action === "again" && (
            <button
              type="button"
              className={btn}
              disabled={busy}
              onClick={async () => {
                const d = await run(() => api.reopen(draft.id));
                if (d) onChanged(d);
              }}
            >
              Post again
            </button>
          )}
        </div>
      )}
      {draft.status === "failed" && (
        <p className={`mt-2 text-sm ${muted}`} title={draft.error_message ?? undefined}>
          Didn't post
        </p>
      )}
      {error && <p className="mt-2 text-sm text-rose-600 dark:text-rose-400">{error}</p>}

      {confirming && (
        <Modal
          title="Post this to X?"
          onClose={() => setConfirming(null)}
          actions={
            <>
              <button type="button" className={btn} onClick={() => setConfirming(null)}>
                Back to editing
              </button>
              <button
                type="button"
                className={btnPrimary}
                disabled={!online}
                title={offlineActionHint(online)}
                autoFocus
                onClick={confirmPublish}
                onKeyDown={(e) => {
                  if (e.key === "Enter") void confirmPublish();
                }}
              >
                Post
              </button>
            </>
          }
        >
          <blockquote className="rounded-lg border border-zinc-200 bg-zinc-50 p-3 text-sm whitespace-pre-wrap dark:border-zinc-800 dark:bg-zinc-900">{confirming.edited_text}</blockquote>
          {postConfirmMediaLine(confirming.media_paths) && (
            <p className={`mt-2 text-xs ${muted}`}>{postConfirmMediaLine(confirming.media_paths)}</p>
          )}
          {warnings.map((w) => (
            <p key={w} className="mt-2 text-sm text-amber-600 dark:text-amber-400">
              {w}
            </p>
          ))}
        </Modal>
      )}
    </article>
  );
}
