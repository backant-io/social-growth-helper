import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { btn, btnGhost, btnPrimary, danger, link, muted } from "../../components/ui";
import { inTauri } from "../../lib/api";
import { COMPOSE_EMOJI, insertAtCaret } from "../../lib/composeEmoji";
import { postLength } from "../../lib/postLength";
import { offlineActionHint, useOnlineStatus } from "../../lib/errors";
import { pickComposeMediaFiles } from "../../lib/pickComposeMedia";
import type { Go } from "../../lib/place";
import type { CreatorSettings, OgcDraft } from "../../lib/types";
import { useLoaded } from "../../lib/useLoaded";
import { isDialogOpen } from "../../phase3/logic";
import { compose, isPosted, useCompose, type Done } from "./compose";
import { ComposerPart } from "./ComposerPart";
import { askForHooks, askForOutline, askForRewrite } from "./help";
import { PostDialog } from "./PostDialog";

function attach(key: number, paths: string[]) {
  if (!isDialogOpen()) void compose().attach(key, paths);
}

function useMediaDrop() {
  useEffect(() => {
    if (!inTauri()) return;
    const listener = import("@tauri-apps/api/webview").then(({ getCurrentWebview }) =>
      getCurrentWebview().onDragDropEvent(({ payload }) => {
        if (payload.type !== "drop") return;
        const ratio = window.devicePixelRatio || 1;
        const target = document.elementFromPoint(payload.position.x / ratio, payload.position.y / ratio)?.closest("[data-part]");
        if (target) attach(Number(target.getAttribute("data-part")), payload.paths);
      }),
    );
    return () => void listener.then((stop) => stop());
  }, []);
}

function DoneLine({ done, go }: { done: Done; go: Go }) {
  if (done.kind === "posted") {
    return (
      <p role="status" className="text-sm">
        {done.count > 1 ? `Posted ${done.count} parts.` : "Posted."}{" "}
        {done.url && (
          <a className={link} href={done.url} target="_blank" rel="noreferrer">
            View on X
          </a>
        )}
      </p>
    );
  }
  const tab = done.kind === "queued" ? "queue" : "drafts";
  return (
    <p role="status" className="text-sm">
      {done.kind === "queued" ? "In the queue." : "Saved in Drafts."}{" "}
      <button type="button" className={link} onClick={() => go({ section: "write", tab })}>
        {done.kind === "queued" ? "Set a time" : "Open drafts"}
      </button>
    </p>
  );
}

const EVENTS = ["publish:update"];
const JOB_WORDS = { posting: "Posting…", saving: "Saving…", queueing: "Saving…", attaching: "Attaching…" };

export function Composer({ settings, go, onLeft }: { settings: CreatorSettings; go: Go; onLeft: () => void }) {
  const { parts, job, error, done, versions } = useCompose();
  const store = compose();
  const online = useOnlineStatus();
  const [activeKey, setActiveKey] = useState(parts[0].key);
  const [isEmojiOpen, setEmojiOpen] = useState(false);
  const [confirming, setConfirming] = useState<OgcDraft[] | null>(null);
  const areas = useRef(new Map<number, HTMLTextAreaElement>());
  useMediaDrop();
  const refreshed = useLoaded(store.refresh, EVENTS);

  const active = parts.find((part) => part.key === activeKey) ?? parts[0];
  const written = parts.filter((part) => part.text.trim() && !isPosted(part));
  const isTooLong = parts.some((part) => postLength(part.text) > settings.max_chars);
  const isWaiting = parts.some(({ draft }) => draft?.status === "publishing" || draft?.status === "unconfirmed" || draft?.unknown_result);
  const cannotLeave = job !== null || written.length === 0 || isTooLong || isWaiting;
  const isWriting = versions.kind === "writing";
  const hasStarted = parts.length > 1 || active.text !== "" || active.draft !== null;

  const confirm = async () => {
    if (cannotLeave || !online) return;
    const drafts = await store.prepare();
    if (drafts.length) setConfirming(drafts);
  };
  const publish = () => {
    if (confirming) void store.publish(confirming).then(onLeft);
    setConfirming(null);
  };
  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key !== "Enter" || !(e.metaKey || e.ctrlKey)) return;
    e.preventDefault();
    void confirm();
  };
  const insertEmoji = (glyph: string) => {
    const area = areas.current.get(active.key);
    const { text, caret } = insertAtCaret(active.text, glyph, area?.selectionStart ?? active.text.length, area?.selectionEnd);
    store.write(active.key, text);
    queueMicrotask(() => {
      area?.focus();
      area?.setSelectionRange(caret, caret);
    });
  };
  const register = (key: number) => (area: HTMLTextAreaElement | null) => {
    if (!area) return;
    areas.current.set(key, area);
    return () => {
      areas.current.delete(key);
    };
  };

  return (
    <section aria-label="Your post" className="space-y-3">
      <div className="rounded-2xl border border-zinc-300 bg-[var(--bg)] px-5 pt-2 pb-3 focus-within:border-zinc-900 dark:border-zinc-700 dark:focus-within:border-zinc-300">
        <div className={parts.length > 1 ? "divide-y divide-zinc-200 dark:divide-zinc-800" : ""}>
          {parts.map((part, index) => (
            <ComposerPart
              key={part.key}
              ref={register(part.key)}
              part={part}
              index={index}
              count={parts.length}
              maxChars={settings.max_chars}
              similarityLimit={settings.similarity_threshold}
              isBusy={job !== null}
              onFocus={() => setActiveKey(part.key)}
              onText={(text) => store.write(part.key, text)}
              onKeyDown={onKeyDown}
              onDetach={(path) => void store.detach(part.key, path)}
              onRemove={() => void store.removePart(part.key)}
              onDecided={store.refresh}
            />
          ))}
        </div>
        {isEmojiOpen && (
          <div role="group" aria-label="Emoji" className="flex flex-wrap gap-0.5 pb-2">
            {COMPOSE_EMOJI.map((glyph) => (
              <button key={glyph} type="button" className="rounded-lg p-1.5 text-lg leading-none hover:bg-zinc-100 dark:hover:bg-zinc-800" aria-label={`Insert ${glyph}`} onClick={() => insertEmoji(glyph)}>
                {glyph}
              </button>
            ))}
          </div>
        )}
        <div className="-mx-2 flex flex-wrap items-center justify-between gap-2 border-t border-zinc-200 pt-3 dark:border-zinc-800">
          <div className="flex flex-wrap items-center">
            <button type="button" className={btnGhost} disabled={job !== null} title="Images, a GIF or a video. You can also drop files on the text." onClick={() => void pickComposeMediaFiles().then((paths) => attach(active.key, paths))}>
              Media
            </button>
            <button type="button" className={btnGhost} aria-expanded={isEmojiOpen} onClick={() => setEmojiOpen((open) => !open)}>
              Emoji
            </button>
            <button type="button" className={btnGhost} disabled={job !== null || isWaiting} title="Make a thread" onClick={() => setActiveKey(store.addPart())}>
              Add part
            </button>
          </div>
          <div className="flex flex-wrap items-center gap-1.5 pr-2">
            <button type="button" className={btnGhost} disabled={cannotLeave} onClick={() => void store.save().then(onLeft)}>
              Save
            </button>
            <button type="button" className={btn} disabled={cannotLeave} onClick={() => void store.queue().then(onLeft)}>
              Queue
            </button>
            <button type="button" className={btnPrimary} disabled={cannotLeave || !online} title={offlineActionHint(online)} onClick={() => void confirm()}>
              {written.length < parts.filter((part) => part.text.trim()).length ? "Post the rest" : "Post"}
            </button>
          </div>
        </div>
      </div>

      <div className="-ml-3 flex flex-wrap items-center gap-x-1" role="group" aria-label="Writing help">
        <button type="button" className={btnGhost} disabled={isWriting} onClick={() => askForHooks(parts[0].text)}>
          Hook ideas
        </button>
        <button type="button" className={btnGhost} disabled={isWriting || !active.text.trim()} onClick={() => askForRewrite(active.text)}>
          Improve my text
        </button>
        <button type="button" className={btnGhost} disabled={isWriting} onClick={() => askForOutline(parts[0].text)}>
          Plan a thread
        </button>
        {hasStarted && (
          <button type="button" className={`${btnGhost} ml-auto`} disabled={job !== null} onClick={() => void store.clear()}>
            Clear
          </button>
        )}
      </div>

      {job && (
        <p role="status" className={`text-sm ${muted}`}>
          {JOB_WORDS[job]}
        </p>
      )}
      {(error ?? refreshed.error) && (
        <p role="alert" className={`text-sm ${danger}`}>
          {error ?? refreshed.error}
        </p>
      )}
      {done && <DoneLine done={done} go={go} />}
      {confirming && <PostDialog drafts={confirming} similarityLimit={settings.similarity_threshold} onBack={() => setConfirming(null)} onPost={publish} />}
    </section>
  );
}
