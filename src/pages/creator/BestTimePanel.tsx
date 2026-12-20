import { useEffect, useState } from "react";
import { muted } from "../../components/ui";
import { bestTimeHourLabel, bestTimeSummary } from "../../lib/creator";
import { creatorApi } from "../../lib/creatorApi";
import type { BestTimeSuggestion } from "../../lib/types";

/**
 * Calm suggest-only hours from local replies / profile visits.
 * Shows an empty state when history is short — never invents generic peaks.
 */
export function BestTimePanel() {
  const api = creatorApi();
  const [suggestion, setSuggestion] = useState<BestTimeSuggestion | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let gone = false;
    api
      .bestTime()
      .then((s) => {
        if (!gone) setSuggestion(s);
      })
      .catch((e) => {
        if (!gone) setError(e instanceof Error ? e.message : String(e));
      });
    return () => {
      gone = true;
    };
  }, [api]);

  if (error) {
    return (
      <section className="space-y-1" aria-label="Best time">
        <h2 className={`text-sm font-medium ${muted}`}>Best time</h2>
        <p className="text-sm text-rose-600 dark:text-rose-400">{error}</p>
      </section>
    );
  }

  if (!suggestion) return null;

  const summary = suggestion.status === "ready" ? bestTimeSummary(suggestion.hours) : null;

  return (
    <section className="space-y-1" aria-label="Best time">
      <h2 className={`text-xs font-medium ${muted}`}>Best time</h2>
      {suggestion.status === "insufficient" || !summary ? (
        <p className={`text-xs ${muted}`}>{suggestion.message}</p>
      ) : (
        <>
          <p className="text-sm">{summary}</p>
          <p className={`text-xs ${muted}`}>{suggestion.message}</p>
          <ul className={`flex flex-wrap gap-x-3 gap-y-1 text-xs ${muted}`} aria-label="Peak hours">
            {suggestion.hours.map((h) => (
              <li key={h.hour}>
                {bestTimeHourLabel(h.hour)}
                <span className="sr-only"> ({h.weight} engagement)</span>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

/** Pure render helper for tests — avoids waiting on useEffect. */
export function BestTimeBody({ suggestion }: { suggestion: BestTimeSuggestion }) {
  const summary = suggestion.status === "ready" ? bestTimeSummary(suggestion.hours) : null;
  if (suggestion.status === "insufficient" || !summary) {
    return <p className={`text-sm ${muted}`}>{suggestion.message}</p>;
  }
  return (
    <>
      <p className="text-sm">{summary}</p>
      <p className={`text-xs ${muted}`}>{suggestion.message}</p>
    </>
  );
}
