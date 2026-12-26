import { useState } from "react";
import { NotRead, ReadFailure } from "../components/ReadFailure";
import { SaveForm } from "../components/SaveForm";
import { ActionNotice, btn, btnGhost, field, muted, Notice } from "../components/ui";
import { errorText } from "../lib/errors";
import { unsaved, useUnsaved } from "../lib/unsaved";
import { useLoaded } from "../lib/useLoaded";
import { p3 } from "./api";

const PLACEHOLDER = "Write like me: blunt, plain words, one specific idea. Never flatter. No hashtags.";
const MAX = 4000;

const typedPrompt = unsaved<string>();
const loadVoice = () => p3.replyVoiceGet();

function PromptForm({ stored, onSaved }: { stored: string; onSaved: () => Promise<void> }) {
  const typed = useUnsaved(typedPrompt);
  const prompt = typed ?? stored;
  const save = async () => {
    const saved = await p3.replyVoiceSetPrompt(prompt);
    await onSaved();
    typedPrompt.settle(typed);
    return saved.prompt ? "Saved. New replies use this prompt." : "Back to the built-in prompt.";
  };
  return (
    <SaveForm
      label="Save"
      isMain
      isChanged={typed !== null && typed.trim() !== stored}
      onSave={save}
      actions={
        prompt && (
          <button type="button" className={btnGhost} onClick={() => typedPrompt.write("")}>
            Clear
          </button>
        )
      }
    >
      <textarea aria-label="Reply system prompt" rows={6} maxLength={MAX} value={prompt} onChange={(e) => typedPrompt.write(e.target.value)} placeholder={PLACEHOLDER} className={`${field} resize-y leading-relaxed`} />
      <p className={`text-xs ${muted}`}>{stored ? "Your prompt is in use." : "The built-in prompt is in use."}</p>
    </SaveForm>
  );
}

/** The reply system prompt and the successful comment formats that Scout reply drafts are built from. */
export function ReplyVoicePanel({ onGoToSettings }: { onGoToSettings: () => void }) {
  const voice = useLoaded(loadVoice);
  const [fetching, setFetching] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const run = async (work: () => Promise<unknown>) => {
    setError(null);
    setNotice(null);
    try {
      await work();
      await voice.reload();
    } catch (e) {
      setError(errorText(e));
    }
  };

  const fetchFormats = async () => {
    setFetching(true);
    await run(async () => {
      const s = await p3.replyFormatsFetch();
      setNotice(s.added.length ? `Added ${s.added.length} format${s.added.length === 1 ? "" : "s"} from ${s.replies_used} replies on ${s.posts_read} posts.` : "Nothing new: these formats are already saved.");
    });
    setFetching(false);
  };

  if (!voice.value) return <NotRead what="your reply prompt" {...voice} />;
  const { prompt, formats } = voice.value;
  const needsModel = error?.toLowerCase().includes("reply model");

  return (
    <div role="tabpanel" aria-label="Replies" className="space-y-8">
      {voice.error && <ReadFailure what="your reply prompt" error={voice.error} reload={voice.reload} />}

      <section className="space-y-3" aria-labelledby="reply-prompt-title">
        <div>
          <h3 id="reply-prompt-title" className="text-sm font-medium">
            Reply prompt
          </h3>
          <p className={`mt-0.5 text-xs ${muted}`}>How the AI should sound when it drafts your Scout replies. Leave empty to use the built-in prompt.</p>
        </div>
        <PromptForm stored={prompt} onSaved={voice.reload} />
      </section>

      <section className="space-y-3 border-t border-zinc-200 pt-5 dark:border-zinc-800" aria-labelledby="reply-formats-title">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-48 flex-1">
            <h3 id="reply-formats-title" className="text-sm font-medium">
              Successful comment formats
            </h3>
            <p className={`mt-0.5 text-xs ${muted}`}>Structures learned from replies that earned likes under your best scouted posts. Structure only, never the words.</p>
          </div>
          <button type="button" className={btn} onClick={() => void fetchFormats()} disabled={fetching}>
            {fetching ? "Reading replies..." : "Fetch successful comment formats"}
          </button>
        </div>
        {error && !needsModel && <Notice tone="error">{error}</Notice>}
        {error && needsModel && (
          <ActionNotice
            tone="error"
            action={
              <button type="button" className={btn} onClick={onGoToSettings}>
                Open AI models
              </button>
            }
          >
            {error}
          </ActionNotice>
        )}
        {notice && <Notice tone="ok">{notice}</Notice>}

        {formats.length === 0 ? (
          <p className={`text-sm ${muted}`}>No formats yet. Scout some posts, then fetch.</p>
        ) : (
          <ul className="divide-y divide-zinc-200 dark:divide-zinc-800">
            {formats.map((f) => (
              <li key={f.id} className="flex items-start gap-3 py-3">
                <input type="checkbox" className="mt-1" checked={f.enabled} aria-label={`Use ${f.name} in replies`} onChange={(e) => void run(() => p3.replyFormatSetEnabled(f.id, e.target.checked))} />
                <div className={`min-w-0 flex-1 ${f.enabled ? "" : "opacity-50"}`}>
                  <p className="text-sm font-medium">
                    {f.name}
                    <span className={`ml-2 font-mono text-xs font-normal ${muted}`}>{f.avg_likes ? `~${Math.round(f.avg_likes)} likes` : ""}</span>
                  </p>
                  <p className="mt-0.5 text-sm leading-relaxed">{f.pattern}</p>
                  {f.when_to_use && <p className={`mt-0.5 text-xs ${muted}`}>Best for: {f.when_to_use}</p>}
                </div>
                <button type="button" className={`${btnGhost} !px-2 !py-1 text-xs`} aria-label={`Delete ${f.name}`} onClick={() => void run(() => p3.replyFormatDelete(f.id))}>
                  Delete
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
