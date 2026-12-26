import { useState } from "react";
import { btn, danger, field, list, muted } from "../../components/ui";
import { api } from "../../lib/api";
import { offlineActionHint, parseLlmError, useOnlineStatus, type ParsedLlmError } from "../../lib/errors";
import type { BenchModelRun, BenchVariant } from "../../lib/types";
import { unsaved, useUnsaved } from "../../lib/unsaved";

const SAMPLE = "We cut database query latency by 60% just by batching our dashboard metrics into one materialized view.";

const typedPost = unsaved<string>();

function VariantRow({ variant }: { variant: BenchVariant }) {
  const { passed, char_count, max_reply_chars, violations, banned_hits } = variant.check;
  const problems = [...banned_hits.map((phrase) => `uses “${phrase}”`), ...violations];
  return (
    <li className="space-y-1 py-3">
      <p className="text-[15px] leading-[1.45] whitespace-pre-wrap">{variant.text}</p>
      <p className={`text-sm ${passed ? muted : danger}`}>{passed ? `${char_count} of ${max_reply_chars} characters` : `Not used: ${problems.join(", ")}`}</p>
    </li>
  );
}

export function TryVoice({ onConnect }: { onConnect: () => void }) {
  const online = useOnlineStatus();
  const post = useUnsaved(typedPost) ?? SAMPLE;
  const [isWriting, setWriting] = useState(false);
  const [result, setResult] = useState<BenchModelRun | null>(null);
  const [failure, setFailure] = useState<ParsedLlmError | null>(null);
  const run = async () => {
    setWriting(true);
    setFailure(null);
    try {
      const { primary } = await api.styleRunBench({ sample_author: null, sample_post_text: post, override_route: null, compare_route: null, example_limit: 5 });
      setResult(primary);
    } catch (e) {
      setFailure(parseLlmError(e));
    } finally {
      setWriting(false);
    }
  };
  return (
    <div className="space-y-3">
      <textarea aria-label="A post to reply to" rows={3} className={field} value={post} onChange={(e) => typedPost.write(e.target.value)} />
      <button type="button" className={btn} disabled={isWriting || !online || !post.trim()} title={offlineActionHint(online)} onClick={() => void run()}>
        {isWriting ? "Writing…" : "Draft replies"}
      </button>
      {failure && (
        <p role="alert" className="flex flex-wrap items-center gap-3 text-sm">
          <span>{failure.message}</span>
          <button type="button" className={btn} onClick={onConnect}>
            Connect an AI
          </button>
        </p>
      )}
      {result && (
        <ul aria-label="Replies in your voice" className={list}>
          {[...result.variants, ...result.rejected_variants].map((variant) => (
            <VariantRow key={variant.text} variant={variant} />
          ))}
        </ul>
      )}
    </div>
  );
}
