import { useState, type CSSProperties, type FormEvent } from "react";
import { NotRead, ReadFailure } from "../../components/ReadFailure";
import { btn, btnGhost, btnPrimary, danger, EmptyBlock, field, list, Modal, muted } from "../../components/ui";
import { AUTO_DM_CONSENT_LINE, dmStatusLine, type AutoDmDraft, type AutoDmQueueView } from "../../lib/autoDm";
import { autoDmApi } from "../../lib/autoDmApi";
import { errorText, offlineActionHint, useOnlineStatus } from "../../lib/errors";
import { useLoaded } from "../../lib/useLoaded";

const loadQueue = () => autoDmApi().queue();

function NewMessage({ isBusy, onAdd }: { isBusy: boolean; onAdd: (handle: string, reason: string) => Promise<boolean> }) {
  const [handle, setHandle] = useState("");
  const [reason, setReason] = useState("");
  const submit = (e: FormEvent) => {
    e.preventDefault();
    void onAdd(handle, reason).then((isAdded) => {
      if (!isAdded) return;
      setHandle("");
      setReason("");
    });
  };
  return (
    <form className="space-y-3" onSubmit={submit}>
      <div className="flex flex-wrap items-end gap-3">
        <label className="min-w-40 flex-1 text-sm">
          <span className={`mb-1 block ${muted}`}>To</span>
          <input className={field} value={handle} onChange={(e) => setHandle(e.target.value)} placeholder="@handle" disabled={isBusy} />
        </label>
        <label className="min-w-56 flex-[2] text-sm">
          <span className={`mb-1 block ${muted}`}>What did they ask?</span>
          <input className={field} value={reason} onChange={(e) => setReason(e.target.value)} placeholder="They asked for the checklist" disabled={isBusy} />
        </label>
        <button type="submit" className={btn} disabled={isBusy || !handle.trim()}>
          Draft a message
        </button>
      </div>
      <p className={`text-xs ${muted}`}>{AUTO_DM_CONSENT_LINE}</p>
    </form>
  );
}

function MessageRow({ draft, isBusy, onText, onSend, onDiscard }: { draft: AutoDmDraft; isBusy: boolean; onText: (text: string) => void; onSend: (text: string) => void; onDiscard: () => void }) {
  const online = useOnlineStatus();
  const [text, setText] = useState(draft.edited_text);
  const line = dmStatusLine(draft);
  return (
    <li className="space-y-2 py-4" data-dm-id={draft.id}>
      <p className="text-sm">
        <span className="font-medium">@{draft.recipient_handle}</span> {draft.trigger_note && <span className={muted}>{draft.trigger_note}</span>}
      </p>
      <textarea
        aria-label={`Message to @${draft.recipient_handle}`}
        className={`${field} block resize-none text-[15px] leading-[1.45]`}
        style={{ fieldSizing: "content", minHeight: "3.5rem" } as CSSProperties}
        value={text}
        readOnly={isBusy}
        onChange={(e) => {
          setText(e.target.value);
          onText(e.target.value);
        }}
      />
      <div className="flex items-center justify-between gap-2">
        <p aria-live="polite" className={`text-sm ${draft.status === "failed" ? danger : muted}`}>
          {line}
        </p>
        <span className="flex shrink-0 gap-1">
          <button type="button" className={btnGhost} disabled={isBusy} onClick={onDiscard}>
            Delete
          </button>
          <button type="button" className={btnPrimary} disabled={isBusy || !online || !text.trim()} title={offlineActionHint(online)} onClick={() => onSend(text.trim())}>
            Send
          </button>
        </span>
      </div>
    </li>
  );
}

export function MessagesPanel() {
  const api = autoDmApi();
  const queue = useLoaded(loadQueue);
  const [isBusy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<{ draft: AutoDmDraft; text: string } | null>(null);

  const run = async (work: () => Promise<string | null>) => {
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      setResult(await work());
      await queue.reload();
      return true;
    } catch (e) {
      setError(errorText(e));
      return false;
    } finally {
      setBusy(false);
    }
  };
  const turnOn = (view: AutoDmQueueView) =>
    void run(async () => {
      await api.saveSettings({ ...view.settings, enabled: true });
      return null;
    });
  const add = (handle: string, reason: string) =>
    run(async () => {
      await api.suggest({ recipient_handle: handle, trigger_kind: "prior_ask", trigger_note: reason });
      return null;
    });
  const keepText = (draft: AutoDmDraft, text: string) => {
    if (text.trim()) void api.edit(draft.id, text).then(() => setError(null), (e) => setError(errorText(e)));
  };
  const send = ({ draft, text }: { draft: AutoDmDraft; text: string }) => {
    setConfirming(null);
    void run(async () => {
      await api.edit(draft.id, text);
      const sent = await api.send(draft.id, text);
      return sent.status === "failed" ? null : `${dmStatusLine(sent) ?? "Sent"} · @${sent.recipient_handle}`;
    });
  };

  const view = queue.value;
  if (!view) return <NotRead what="your messages" {...queue} />;
  if (!view.settings.enabled) {
    return (
      <EmptyBlock
        title="Messages are off"
        action={
          <button type="button" className={btnPrimary} disabled={isBusy} onClick={() => turnOn(view)}>
            Turn on messages
          </button>
        }
      >
        {AUTO_DM_CONSENT_LINE}
      </EmptyBlock>
    );
  }
  return (
    <div role="tabpanel" aria-label="Messages" className="space-y-6">
      <NewMessage isBusy={isBusy} onAdd={add} />
      {queue.error && <ReadFailure what="your messages" error={queue.error} reload={queue.reload} />}
      {error && (
        <p role="alert" className={`text-sm ${danger}`}>
          {error}
        </p>
      )}
      {result && (
        <p role="status" className="text-sm">
          {result}
        </p>
      )}
      {view.drafts.length > 0 && (
        <ul aria-label="Message drafts" className={list}>
          {view.drafts.map((draft) => (
            <MessageRow
              key={`${draft.id}:${draft.status}`}
              draft={draft}
              isBusy={isBusy}
              onText={(text) => keepText(draft, text)}
              onSend={(text) => setConfirming({ draft, text })}
              onDiscard={() =>
                void run(async () => {
                  await api.discard(draft.id);
                  return null;
                })
              }
            />
          ))}
        </ul>
      )}
      {confirming && (
        <Modal
          title="Send this message?"
          onClose={() => setConfirming(null)}
          actions={
            <>
              <button type="button" className={btn} onClick={() => setConfirming(null)}>
                Back
              </button>
              <button type="button" className={btnPrimary} data-autofocus onClick={() => send(confirming)}>
                Send
              </button>
            </>
          }
        >
          <p className={`mb-2 text-sm ${muted}`}>To @{confirming.draft.recipient_handle}</p>
          <blockquote className="rounded-lg border border-zinc-200 bg-zinc-50 p-3 text-sm break-words whitespace-pre-wrap dark:border-zinc-800 dark:bg-zinc-900">{confirming.text}</blockquote>
        </Modal>
      )}
    </div>
  );
}
