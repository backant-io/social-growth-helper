import { useState } from "react";
import { publishResultApi, unknownResultWords } from "../lib/publishResult";
import type { UnknownResult } from "../lib/types";
import { btn, input, muted } from "./ui";

interface Props {
  result: UnknownResult;
  draftId: string;
  onDecided: (answer: "on_x" | "not_on_x") => Promise<void>;
  onDiscard: () => Promise<void>;
}

export function UnknownResultPanel({ result, draftId, onDecided, onDiscard }: Props) {
  const [link, setLink] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const words = unknownResultWords(result, draftId);

  const decide = async (answer: "on_x" | "not_on_x") => {
    setBusy(true);
    setError(null);
    try {
      await (answer === "on_x" ? publishResultApi.isOnX(result.draft_id, link) : publishResultApi.isNotOnX(result.draft_id));
      await onDecided(answer);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="mt-2 space-y-2 text-sm" data-testid="unknown-result">
      <p className={muted}>
        {words.question}{" "}
        <a className="underline" href={result.look_url} target="_blank" rel="noreferrer">
          Look on X
        </a>
      </p>
      <div className="flex flex-wrap items-center gap-2">
        <input className={`${input} w-44`} value={link} onChange={(e) => setLink(e.target.value)} placeholder="Link (optional)" aria-label="Link of the post on X" disabled={busy} />
        <button type="button" className={btn} disabled={busy} onClick={() => void decide("on_x")}>
          It is on X
        </button>
        {words.notOnX && (
          <button type="button" className={btn} disabled={busy} onClick={() => void decide("not_on_x")}>
            {words.notOnX}
          </button>
        )}
        {!words.notOnX && result.draft_id === draftId && (
          <button type="button" className={btn} disabled={busy} onClick={() => void onDiscard()}>
            Discard
          </button>
        )}
      </div>
      {error && <p className="text-rose-600 dark:text-rose-400">{error}</p>}
    </div>
  );
}
