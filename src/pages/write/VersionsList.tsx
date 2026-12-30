import { useState } from "react";
import { btn, btnGhost, field, list, LoadingBlock, muted } from "../../components/ui";
import { postConfirmMediaLine } from "../../lib/creator";
import { creatorApi } from "../../lib/creatorApi";
import { parseLlmError } from "../../lib/errors";
import type { Go } from "../../lib/place";
import type { OgcDraft } from "../../lib/types";
import { compose, useCompose, type Source } from "./compose";
import type { Part } from "./parts";
import type { WriteStart } from "./work";

function SourceQuote({ source }: { source: Source }) {
  return (
    <blockquote className={`line-clamp-3 border-l-2 border-zinc-300 pl-3 text-sm whitespace-pre-wrap dark:border-zinc-700 ${muted}`}>
      {source.handle && <span className="font-medium">@{source.handle}: </span>}
      {source.text}
    </blockquote>
  );
}

function MoreVersions({ start, drafts: [draft] }: { start: WriteStart; drafts: OgcDraft[] }) {
  const [change, setChange] = useState("");
  const make = draft ? () => creatorApi().again(draft.id, change) : start.make;
  return (
    <form
      className="flex items-center gap-2"
      onSubmit={(e) => {
        e.preventDefault();
        void compose().begin({ ...start, make });
      }}
    >
      <input className={field} aria-label="What should change?" placeholder="What should change? For example: shorter, about my last launch" value={change} onChange={(e) => setChange(e.target.value)} />
      <button type="submit" className={btn}>
        3 more
      </button>
    </form>
  );
}

const isSameText = (text: Part[], field: Part[]) => text.length === field.length && text.every(({ key }, index) => key === field[index].key);

export function VersionsList({ go }: { go: Go }) {
  const { versions, parts, job } = useCompose();
  const store = compose();
  if (versions.kind === "none") return null;
  const start = versions.kind === "kept" ? null : versions.start;
  const label = start?.label ?? "Your earlier text";
  const failure = versions.kind === "failed" ? parseLlmError(versions.reason) : null;
  const isUsed = ({ id }: OgcDraft) => parts.some(({ given }) => given?.version === id);
  const drafts = versions.kind === "ready" ? versions.drafts : [];

  return (
    <section aria-label={label} className="space-y-3">
      <div className="flex items-center justify-between gap-3">
        <h2 className="text-base font-semibold">{label}</h2>
        <button type="button" className={btnGhost} onClick={store.closeVersions}>
          Close
        </button>
      </div>
      {start?.source && <SourceQuote source={start.source} />}
      {versions.kind === "writing" && <LoadingBlock label="Writing 3 versions" />}
      {failure && start && (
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
            <li key={text.map(({ key }) => key).join()} className="flex items-start justify-between gap-4 py-3.5">
              <div className="min-w-0">
                <p className={`text-xs ${muted}`}>{["Your text", postConfirmMediaLine(text.flatMap(({ media }) => media))].filter(Boolean).join(" · ")}</p>
                <p className="line-clamp-3 text-[15px] leading-[1.45] whitespace-pre-wrap">{text.map((part) => part.text).join("\n\n")}</p>
              </div>
              <button type="button" className={btn} disabled={job !== null || isSameText(text, parts)} onClick={() => store.pickOwnText(text)}>
                {isSameText(text, parts) ? "In use" : "Use"}
              </button>
            </li>
          ))}
          {drafts.map((draft, index) => (
            <li key={draft.id} className="flex items-start justify-between gap-4 py-3.5">
              <p className="min-w-0 text-[15px] leading-[1.45] break-words whitespace-pre-wrap">{draft.edited_text}</p>
              <button type="button" className={btn} aria-label={`Use version ${index + 1}`} disabled={job !== null || isUsed(draft)} onClick={() => store.pick(draft)}>
                {isUsed(draft) ? "In use" : "Use"}
              </button>
            </li>
          ))}
        </ul>
      )}
      {versions.kind === "ready" && <MoreVersions start={versions.start} drafts={drafts} />}
    </section>
  );
}
