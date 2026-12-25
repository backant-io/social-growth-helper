import { btn, btnGhost, list, LoadingBlock, muted } from "../../components/ui";
import { parseLlmError } from "../../lib/errors";
import type { Go } from "../../lib/place";
import { compose, useCompose, type Source } from "./compose";

function SourceQuote({ source }: { source: Source }) {
  return (
    <blockquote className={`line-clamp-3 border-l-2 border-zinc-300 pl-3 text-sm whitespace-pre-wrap dark:border-zinc-700 ${muted}`}>
      {source.handle && <span className="font-medium">@{source.handle}: </span>}
      {source.text}
    </blockquote>
  );
}

export function VersionsList({ go }: { go: Go }) {
  const { versions, parts, job } = useCompose();
  const store = compose();
  if (versions.kind === "none") return null;
  const { start } = versions;
  const failure = versions.kind === "failed" ? parseLlmError(versions.reason) : null;
  const usedId = parts[0].draft?.id;
  const drafts = versions.kind === "ready" ? versions.drafts : [];

  return (
    <section aria-label={start.label} className="space-y-3">
      <div className="flex items-center justify-between gap-3">
        <h2 className="text-base font-semibold">{start.label}</h2>
        <div className="flex items-center">
          {versions.kind === "ready" && (
            <button type="button" className={btnGhost} onClick={() => void store.begin(start)}>
              3 more
            </button>
          )}
          <button type="button" className={btnGhost} onClick={store.closeVersions}>
            Close
          </button>
        </div>
      </div>
      {start.source && <SourceQuote source={start.source} />}
      {versions.kind === "writing" && <LoadingBlock label="Writing 3 versions" />}
      {failure && (
        <p role="alert" className="flex flex-wrap items-center gap-3 text-sm">
          <span>{failure.message}</span>
          {failure.isUnsetRoute || failure.isAuthError ? (
            <button type="button" className={btn} onClick={() => go({ section: "settings", tab: "models" })}>
              Connect an AI
            </button>
          ) : (
            <button type="button" className={btn} onClick={() => void store.begin(start)}>
              Try again
            </button>
          )}
        </p>
      )}
      {versions.mine.length + drafts.length > 0 && (
        <ul className={list}>
          {versions.mine.map((text) => (
            <li key={text[0].key} className="flex items-start justify-between gap-4 py-3.5">
              <div className="min-w-0">
                <p className={`text-xs ${muted}`}>Your text</p>
                <p className="line-clamp-3 text-[15px] leading-[1.45] whitespace-pre-wrap">{text.map((part) => part.text).join("\n\n")}</p>
              </div>
              <button type="button" className={btn} disabled={job !== null || text[0].key === parts[0].key} onClick={() => store.pickOwnText(text)}>
                {text[0].key === parts[0].key ? "In use" : "Use"}
              </button>
            </li>
          ))}
          {drafts.map((draft, index) => (
            <li key={draft.id} className="flex items-start justify-between gap-4 py-3.5">
              <p className="min-w-0 text-[15px] leading-[1.45] break-words whitespace-pre-wrap">{draft.edited_text}</p>
              <button type="button" className={btn} aria-label={`Use version ${index + 1}`} disabled={job !== null || usedId === draft.id} onClick={() => store.pick(draft)}>
                {usedId === draft.id ? "In use" : "Use"}
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
