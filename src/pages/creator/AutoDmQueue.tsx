import { useCallback, useEffect, useState, type CSSProperties } from "react";
import { btn, btnPrimary, field, LoadingBlock, Modal, muted, Notice } from "../../components/ui";
import {
  AUTO_DM_CONSENT_LINE,
  dmStatusLine,
  type AutoDmDraft,
  type AutoDmQueueView,
  type AutoDmTriggerKind,
} from "../../lib/autoDm";
import { autoDmApi } from "../../lib/autoDmApi";
import { offlineActionHint, useOnlineStatus } from "../../lib/errors";

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const iconBtn = "rounded-full p-1.5 text-zinc-500 transition-colors hover:bg-zinc-100 hover:text-zinc-950 disabled:opacity-40 dark:hover:bg-zinc-800 dark:hover:text-zinc-50";

/**
 * Growth hacking > DMs — drafted review queue only.
 * Suggest into the list, edit or discard, Send only after confirm (ownership gate).
 */
export function AutoDmQueue({ locked, onGoToSettings }: { locked: boolean; onGoToSettings?: () => void }) {
  const api = autoDmApi();
  const online = useOnlineStatus();
  const [view, setView] = useState<AutoDmQueueView | null>(null);
  const [handle, setHandle] = useState("");
  const [note, setNote] = useState("");
  const [trigger, setTrigger] = useState<AutoDmTriggerKind>("prior_ask");
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<AutoDmDraft | null>(null);

  const load = useCallback(async () => {
    setView(await api.queue());
  }, [api]);

  useEffect(() => {
    load().catch((e) => setError(message(e)));
  }, [load]);

  const run = async (label: string, fn: () => Promise<void>) => {
    setBusy(label);
    setError(null);
    setStatus(null);
    try {
      await fn();
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(null);
    }
  };

  const suggest = () =>
    run("suggest", async () => {
      await api.suggest({
        recipient_handle: handle,
        trigger_kind: trigger,
        trigger_note: note,
      });
      setHandle("");
      setNote("");
      await load();
      setStatus("Draft added to the review queue.");
    });

  if (!view) {
    return (
      <div className="space-y-5">
        <p className={`text-sm ${muted}`}>{AUTO_DM_CONSENT_LINE}</p>
        <p className={`text-sm ${muted}`}>Nothing sends until you confirm. No Autopilot.</p>
        {error ? <Notice tone="error">{error}</Notice> : <LoadingBlock label="Loading DM queue…" />}
      </div>
    );
  }

  const off = !view.settings.enabled;

  return (
    <div className="space-y-5">
      <p className={`text-sm ${muted}`}>{view.consent_line || AUTO_DM_CONSENT_LINE}</p>
      <p className={`text-sm ${muted}`}>Nothing sends until you confirm. No Autopilot.</p>

      {off && (
        <Notice tone="info">
          Auto DM is off.{" "}
          {onGoToSettings ? (
            <button type="button" className="underline" onClick={onGoToSettings}>
              Turn it on in Settings
            </button>
          ) : (
            "Turn it on in Settings → Advanced → Growth hacking."
          )}
        </Notice>
      )}

      {!off && (
        <form
          className="space-y-3 border-t border-zinc-200 pt-4 dark:border-zinc-800"
          onSubmit={(e) => {
            e.preventDefault();
            void suggest();
          }}
        >
          <div className="flex flex-wrap items-end gap-2">
            <label className="block min-w-[10rem] flex-1 text-sm">
              <span className={`mb-1 block ${muted}`}>@handle</span>
              <input className={field} value={handle} onChange={(e) => setHandle(e.target.value)} placeholder="alice" disabled={busy !== null || locked} />
            </label>
            <label className="block min-w-[12rem] flex-[2] text-sm">
              <span className={`mb-1 block ${muted}`}>Why they asked</span>
              <input className={field} value={note} onChange={(e) => setNote(e.target.value)} placeholder="They messaged first" disabled={busy !== null || locked} />
            </label>
          </div>
          <div className="flex flex-wrap items-center gap-3">
            <label className="flex items-center gap-2 text-sm">
              <input type="radio" name="dm-trigger" checked={trigger === "prior_ask"} onChange={() => setTrigger("prior_ask")} disabled={busy !== null} />
              Messaged first
            </label>
            <label className="flex items-center gap-2 text-sm">
              <input type="radio" name="dm-trigger" checked={trigger === "keyword_reply"} onChange={() => setTrigger("keyword_reply")} disabled={busy !== null} />
              Keyword reply
            </label>
            <button type="submit" className={btn} disabled={busy !== null || locked || !handle.trim()}>
              {busy === "suggest" ? "Adding…" : "Add draft"}
            </button>
          </div>
        </form>
      )}

      {error && <Notice tone="error">{error}</Notice>}
      {status && (
        <p className={`text-sm ${muted}`} aria-live="polite">
          {status}
        </p>
      )}

      {!off && view.confirmed_today > 0 && (
        <p className={`text-sm ${muted}`}>
          Confirmed today {view.confirmed_today}/{view.settings.daily_cap}
        </p>
      )}

      {view.drafts.length === 0 ? (
        <div className="space-y-1">
          <p className="text-sm font-medium">No drafts in review</p>
          <p className={`text-sm ${muted}`}>{off ? "Turn Auto DM on to suggest drafts here." : "Add a draft for someone who asked first. Edit it, then Send with confirm."}</p>
        </div>
      ) : (
        <ul className="divide-y divide-zinc-200 dark:divide-zinc-800" aria-label="DM review queue">
          {view.drafts.map((d) => (
            <DmRow
              key={d.id}
              draft={d}
              locked={locked || off}
              online={online}
              busy={busy === d.id}
              onChanged={async () => {
                await load();
              }}
              onConfirm={(draft) => setConfirming(draft)}
              onBusy={(v) => setBusy(v)}
              onError={setError}
            />
          ))}
        </ul>
      )}

      <p className={`text-sm ${muted}`}>Nothing sends until you confirm.</p>

      {confirming && (
        <Modal
          title="Send this DM?"
          onClose={() => setConfirming(null)}
          actions={
            <>
              <button type="button" className={btn} onClick={() => setConfirming(null)}>
                Back to editing
              </button>
              <button
                type="button"
                className={btnPrimary}
                disabled={!online || busy !== null}
                title={offlineActionHint(online) ?? undefined}
                autoFocus
                onClick={() =>
                  void run(confirming.id, async () => {
                    const target = confirming;
                    setConfirming(null);
                    const result = await api.send(target.id, target.edited_text);
                    await load();
                    if (result.status === "sent") setStatus(`Sent to @${result.recipient_handle}.`);
                  })
                }
              >
                Send
              </button>
            </>
          }
        >
          <p className={`mb-2 text-sm ${muted}`}>@{confirming.recipient_handle}</p>
          <blockquote className="rounded-lg border border-zinc-200 bg-zinc-50 p-3 text-sm whitespace-pre-wrap dark:border-zinc-800 dark:bg-zinc-900">{confirming.edited_text}</blockquote>
        </Modal>
      )}
    </div>
  );
}

function DmRow({
  draft,
  locked,
  online,
  busy,
  onChanged,
  onConfirm,
  onBusy,
  onError,
}: {
  draft: AutoDmDraft;
  locked: boolean;
  online: boolean;
  busy: boolean;
  onChanged: () => Promise<void>;
  onConfirm: (d: AutoDmDraft) => void;
  onBusy: (id: string | null) => void;
  onError: (m: string | null) => void;
}) {
  const api = autoDmApi();
  const [text, setText] = useState(draft.edited_text);

  useEffect(() => setText(draft.edited_text), [draft.edited_text]);

  const dirty = text !== draft.edited_text;
  const line = dmStatusLine(draft);

  async function save(): Promise<AutoDmDraft | undefined> {
    onBusy(draft.id);
    onError(null);
    try {
      const d = await api.edit(draft.id, text);
      await onChanged();
      return d;
    } catch (e) {
      onError(message(e));
      return undefined;
    } finally {
      onBusy(null);
    }
  }

  async function startSend() {
    if (locked || !text.trim()) return;
    const saved = dirty ? await save() : draft;
    if (saved) onConfirm(saved);
  }

  return (
    <li className="py-4" data-dm-id={draft.id}>
      <div className={`mb-1 flex flex-wrap items-baseline gap-x-2 text-sm ${muted}`}>
        <span className="font-medium text-zinc-950 dark:text-zinc-50">@{draft.recipient_handle}</span>
        <span>·</span>
        <span>{draft.trigger_kind === "keyword_reply" ? "Keyword reply" : "Messaged first"}</span>
        {draft.trigger_note && (
          <>
            <span>·</span>
            <span>{draft.trigger_note}</span>
          </>
        )}
      </div>
      <textarea
        aria-label={`DM to @${draft.recipient_handle}`}
        className="block w-full resize-none bg-transparent text-[15px] leading-[1.4] outline-none disabled:opacity-70"
        style={{ fieldSizing: "content", minHeight: "2.5rem" } as CSSProperties}
        value={text}
        disabled={busy || locked}
        onChange={(e) => setText(e.target.value)}
        onBlur={() => {
          if (dirty && !busy && text.trim()) void save();
        }}
      />
      <div className="mt-1 flex items-center justify-between gap-2">
        <button
          type="button"
          aria-label="Discard draft"
          title="Discard"
          className={iconBtn}
          disabled={busy || locked}
          onClick={() => {
            onBusy(draft.id);
            onError(null);
            void api
              .discard(draft.id)
              .then(onChanged)
              .catch((e) => onError(message(e)))
              .finally(() => onBusy(null));
          }}
        >
          <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" aria-hidden="true">
            <path d="M6 6l12 12M18 6 6 18" />
          </svg>
        </button>
        <button
          type="button"
          className="rounded-full bg-zinc-950 px-4 py-1.5 text-sm font-bold text-white transition-opacity hover:opacity-90 disabled:opacity-40 dark:bg-zinc-50 dark:text-zinc-950"
          disabled={busy || !online || locked || !text.trim()}
          title={offlineActionHint(online) ?? undefined}
          onClick={() => void startSend()}
        >
          Send
        </button>
      </div>
      {line && (
        <p className={`mt-2 text-sm ${muted}`} aria-live="polite">
          {line}
        </p>
      )}
    </li>
  );
}
