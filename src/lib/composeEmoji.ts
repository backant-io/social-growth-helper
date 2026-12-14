/** Compact fixed set for Compose — common X-safe glyphs, no remote picker. */
export const COMPOSE_EMOJI = ["👍", "🔥", "😂", "🙏", "✨", "❤️", "🚀", "👀", "✅", "💯"] as const;

/**
 * Inserts `insert` at a textarea selection (UTF-16 offsets, matching
 * `selectionStart` / `selectionEnd`). Replaces the selected range when start ≠ end.
 */
export function insertAtCaret(
  text: string,
  insert: string,
  start: number,
  end: number = start,
): { text: string; caret: number } {
  const safeStart = Math.max(0, Math.min(start, text.length));
  const safeEnd = Math.max(safeStart, Math.min(end, text.length));
  const next = text.slice(0, safeStart) + insert + text.slice(safeEnd);
  return { text: next, caret: safeStart + insert.length };
}
