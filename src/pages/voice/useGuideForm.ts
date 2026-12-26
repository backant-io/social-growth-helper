import { api } from "../../lib/api";
import type { StyleGuide } from "../../lib/types";
import { hasWord, unsaved, useSetting, type Edits, type Setting } from "../../lib/unsaved";

export interface GuideForm extends StyleGuide {
  bannedWord: string;
  learnedWord: string;
}

const typedGuide = unsaved<Edits<GuideForm>>();
const asForm = (guide: StyleGuide): GuideForm => ({ ...guide, bannedWord: "", learnedWord: "" });
const loadGuide = async () => asForm(await api.styleGetActiveGuide());

export function withWord(words: string[], typed: string): string[] {
  const word = typed.trim();
  return !word || hasWord(words, word) ? words : [...words, word];
}

export async function saveGuide({ free_text_guide, max_reply_chars, emoji_policy, hashtag_policy, banned_patterns, bannedWord, learned_rules, learnedWord }: GuideForm, note: string | null): Promise<GuideForm> {
  const saved = await api.styleSaveGuideVersion({
    free_text_guide,
    max_reply_chars,
    emoji_policy,
    hashtag_policy,
    banned_patterns: withWord(banned_patterns, bannedWord),
    learned_rules: withWord(learned_rules, learnedWord),
    note,
  });
  return asForm(saved);
}

export function useGuideForm(): Setting<GuideForm> {
  return useSetting(loadGuide, typedGuide);
}
