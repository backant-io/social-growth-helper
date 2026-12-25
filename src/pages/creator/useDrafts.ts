import { useCallback, useRef, useState, type SetStateAction } from "react";
import type { CreatorApi } from "../../lib/creatorApi";
import type { OgcDraft } from "../../lib/types";

export function useDrafts(api: Pick<CreatorApi, "drafts">) {
  const [drafts, showDrafts] = useState<OgcDraft[]>([]);
  const changes = useRef(0);

  const setDrafts = useCallback((next: SetStateAction<OgcDraft[]>) => {
    changes.current += 1;
    showDrafts(next);
  }, []);

  const loadDrafts = useCallback(async () => {
    let before: number;
    let stored: OgcDraft[];
    do {
      before = changes.current;
      stored = await api.drafts();
    } while (changes.current !== before);
    showDrafts(stored);
  }, [api]);

  return { drafts, setDrafts, loadDrafts };
}
