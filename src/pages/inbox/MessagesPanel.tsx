import { useEffect, useState, type CSSProperties, type FormEvent } from "react";
import { InlineModelGuard } from "../../components/InlineModelGuard";
import { NotRead, ReadFailure } from "../../components/ReadFailure";
import { btn, btnGhost, btnPrimary, danger, Disclosure, EmptyBlock, field, list, Modal, muted } from "../../components/ui";
import { AUTO_DM_CONSENT_LINE, dmStatusLine, isPossiblyOnX, type AutoDmDraft, type AutoDmQueueView } from "../../lib/autoDm";
import { autoDmApi } from "../../lib/autoDmApi";
import { errorText, offlineActionHint, useOnlineStatus } from "../../lib/errors";
import { ago } from "../../lib/growth";
import type { Go } from "../../lib/place";
import { unsaved, useUnsaved } from "../../lib/unsaved";
import { useLoaded } from "../../lib/useLoaded";
import { p3 } from "../../phase3/api";

const HANDLE = /^@?[A-Za-z0-9_]{1,15}$/;
const loadQueue = () => autoDmApi().queue();
const loadCompletion = () => p3.completionStatus();

type Writer = "ai" | "user";

interface NewText {
  handle: string;
  question: string;
  writer: Writer | null;
  problem: { text: string; isOfTheAi: boolean } | null;
}

const EMPTY: NewText = { handle: "", question: "", writer: null, problem: null };
const typedMessage = unsaved<NewText>();
const change = (part: Partial<NewText>) => typedMessage.write({ ...EMPTY, ...typedMessage.read(), ...part });

function NewMessage({ canDraft, onAdded }: { canDraft: boolean; onAdded: () => Promise<void> }) {
  const { handle, question, writer, problem } = useUnsaved(typedMessage) ?? EMPTY;
  const isBusy = writer !== null;
  useEffect(
    () =>
      typedMessage.subscribe(() => {
        if (!typedMessage.read()) void onAdded();
      }),
    [onAdded],
  );

  const add = async (next: Writer) => {
    if (!HANDLE.test(handle.trim())) {
      change({ problem: { text: "Enter a valid @handle.", isOfTheAi: false } });
      return;
    }
    change({ writer: next, problem: null });
    try {
      await autoDmApi().suggest({ recipient_handle: handle, trigger_kind: "prior_ask", trigger_note: question, text: next === "ai" ? null : "" });
      typedMessage.write(null);
    } catch (e) {
      change({ writer: null, problem: { text: errorText(e), isOfTheAi: next === "ai" } });
    }
  };
  const submit = (e: FormEvent) => {
    e.preventDefault();
    void add(canDraft ? "ai" : "user");
  };

  return (
    <form className="space-y-3" onSubmit={submit}>
      <div className="flex flex-wrap items-end gap-3">
        <label className="min-w-40 flex-1 text-sm">
          <span className={`mb-1 block ${muted}`}>To</span>
          <input className={field} value={handle} onChange={(e) => change({ handle: e.target.value })} placeholder="@handle" disabled={isBusy} />
        </label>
        <label className="min-w-56 flex-[2] text-sm">
          <span className={`mb-1 block ${muted}`}>What did they ask?</span>
          <input className={field} value={question} onChange={(e) => change({ question: e.target.value })} placeholder="They asked for the checklist" disabled={isBusy} />
        </label>
        <button type="submit" className={btn} disabled={isBusy || !handle.trim() || !question.trim()}>
          {writer === "ai" ? "Writing…" : canDraft ? "Draft a message" : "Write a message"}
        </button>
      </div>
      {problem && (
        <p role="alert" className={`flex flex-wrap items-center gap-3 text-sm ${danger}`}>
          <span>{problem.text}</span>
          {problem.isOfTheAi && (
            <button type="button" className={btn} onClick={() => void add("user")}>
              Write it yourself
            </button>
          )}
        </p>
      )}
      <p className={`text-xs ${muted}`}>{AUTO_DM_CONSENT_LINE}</p>
    </form>
  );
}

function MessageRow({ draft, isBusy, onText, onSend, onDiscard }: { draft: AutoDmDraft; isBusy: boolean; onText: (text: string) => void; onSend: (text: string) => void; onDiscard: () => void }) {
  const online = useOnlineStatus();
  const [text, setText] = useState(draft.edited_text);
  const line = dmStatusLine(draft);
  const mayBeSent = isPossiblyOnX(draft);
  return (
    <li className="space-y-2 py-4" data-dm-id={draft.id}>
      <p className="text-sm">
        <span className="font-medium">@{draft.recipient_handle}</span> {draft.trigger_note && <span className={muted}>{draft.trigger_note}</span>}
      </p>
      <textarea
        aria-label={`Message to @${draft.recipient_handle}`}
        className={`${field} block resize-none text-[15px] leading-[1.45] read-only:opacity-70`}
        style={{ fieldSizing: "content", minHeight: "3.5rem" } as CSSProperties}
        value={text}
        placeholder="Write your message"
        readOnly={isBusy || mayBeSent}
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
            {mayBeSent ? "Send again" : "Send"}
          </button>
        </span>
      </div>
    </li>
  );
}

function SentMessages({ sent }: { sent: AutoDmDraft[] }) {
  return (
    <Disclosure summary={`Sent (${sent.length})`}>
      <ul className="space-y-2 text-sm">
        {sent.map((message) => (
          <li key={message.id} className="flex items-baseline justify-between gap-4">
            <span className="min-w-0 truncate">
              <span className="font-medium">@{message.recipient_handle}</span> <span className={muted}>{message.edited_text}</span>
            </span>
            {message.sent_at && <span className={`shrink-0 text-xs ${muted}`}>{ago(message.sent_at)}</span>}
          </li>
        ))}
      </ul>
    </Disclosure>
  );
}

export function MessagesPanel({ go }: { go: Go }) {
  const api = autoDmApi();
  const queue = useLoaded(loadQueue);
  const completion = useLoaded(loadCompletion);
  const [isBusy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<{ draft: AutoDmDraft; text: string } | null>(null);
  const canDraft = completion.value?.drafting ?? false;

  const run = async (work: () => Promise<string | null>) => {
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      setResult(await work());
      await queue.reload();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const turnOn = (view: AutoDmQueueView) =>
    void run(async () => {
      await api.saveSettings({ ...view.settings, enabled: true });
      return null;
    });
  const keepText = (draft: AutoDmDraft, text: string) => {
    if (text.trim()) void api.edit(draft.id, text).then(() => setError(null), (e) => setError(errorText(e)));
  };
  const send = ({ draft, text }: { draft: AutoDmDraft; text: string }) => {
    setConfirming(null);
    void run(async () => {
      if (!isPossiblyOnX(draft)) await api.edit(draft.id, text);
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
      {completion.value && !canDraft && <InlineModelGuard compact taskType="reply_drafting" onAssigned={completion.reload} onGoToSettings={() => go({ section: "settings", tab: "models" })} />}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <p className={`text-sm ${muted}`}>Messages are private: the app does not read them and opens a chat only to send what you confirm.</p>
        <button type="button" className={btn} onClick={() => void api.openMessagesOnX().catch((e) => setError(errorText(e)))}>
          Open messages on X
        </button>
      </div>
      <NewMessage canDraft={canDraft} onAdded={queue.reload} />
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
      {view.sent.length > 0 && <SentMessages sent={view.sent} />}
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
