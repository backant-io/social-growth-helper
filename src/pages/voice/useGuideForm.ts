import { api } from "../../lib/api";
import type { StyleGuide } from "../../lib/types";
import { unsaved, useUnsaved } from "../../lib/unsaved";

interface Changes {
  guide: Partial<StyleGuide>;
  bannedWord: string;
  learnedWord: string;
}

const NONE: Changes = { guide: {}, bannedWord: "", learnedWord: "" };
const changes = unsaved<Changes>();

export function withWord(words: string[], typed: string): string[] {
  const word = typed.trim();
  if (!word || words.some((other) => other.toLowerCase() === word.toLowerCase())) return words;
  return [...words, word];
}

export function useGuideForm(stored: StyleGuide, note: string | null) {
  const typed = useUnsaved(changes);
  const { guide, bannedWord, learnedWord } = typed ?? NONE;
  const form = { ...stored, ...guide };
  return {
    form,
    bannedWord,
    learnedWord,
    isChanged: typed !== null,
    change: (part: Partial<StyleGuide>, typedWords: Partial<Omit<Changes, "guide">> = {}) => changes.write({ bannedWord, learnedWord, ...typedWords, guide: { ...guide, ...part } }),
    save: async (afterSave: () => Promise<void>) => {
      const { free_text_guide, max_reply_chars, emoji_policy, hashtag_policy } = form;
      const saved = await api.styleSaveGuideVersion({
        free_text_guide,
        max_reply_chars,
        emoji_policy,
        hashtag_policy,
        banned_patterns: withWord(form.banned_patterns, bannedWord),
        learned_rules: withWord(form.learned_rules, learnedWord),
        note,
      });
      await afterSave();
      changes.settle(typed);
      return saved;
    },
  };
}
