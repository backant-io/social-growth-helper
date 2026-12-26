import { useCallback, useSyncExternalStore } from "react";
import { listen } from "../lib/api";
import { errorText } from "../lib/errors";
import { p3 } from "./api";
import { enqueueGeneration } from "./genQueue";
import { replyInFlight } from "./logic";
import { enqueueSend, waitUntilDraftSettles } from "./sendQueue";
import type { ComposeMode, DraftView, ModelProblem } from "./types";

export interface Reply {
  draft: DraftView | null;
  typed: string | null;
  earlier: string[];
  changes: number;
  writingFrom: number | null;
  isSending: boolean;
  isAskingToSkip: boolean;
  error: string | null;
}

export interface Confirmed {
  text: string;
  mode: ComposeMode;
  alsoLike: boolean;
}

type OpenDraft = () => Promise<DraftView>;

const NEW: Reply = { draft: null, typed: null, earlier: [], changes: 0, writingFrom: null, isSending: false, isAskingToSkip: false, error: null };
const replies = new Map<string, Reply>();
const readers = new Set<() => void>();
const saving = new Map<string, Promise<void>>();

export const replyOf = (id: string): Reply => replies.get(id) ?? NEW;
export const textOf = ({ typed, draft }: Reply, first: string | null) => typed ?? (draft?.edited_text || first || "");
export const waitsForDraft = ({ writingFrom, changes }: Reply) => writingFrom === changes;

const tellReaders = () => readers.forEach((read) => read());

export function changeReply(id: string, patch: Partial<Reply>): void {
  replies.set(id, { ...replyOf(id), ...patch });
  tellReaders();
}

export function forgetAllReplies(): void {
  replies.clear();
  tellReaders();
}

const withDraft = (draft: DraftView): Partial<Reply> => (draft.status === "published" ? { draft, typed: null, earlier: [] } : { draft });

function follow(id: string, reader: () => void): () => void {
  readers.add(reader);
  const refresh = async () => {
    const draftId = replyOf(id).draft?.id;
    if (draftId) changeReply(id, withDraft(await p3.draftGet(draftId)));
  };
  const listening = listen<{ draft_id: string }>("publish:update", (payload) => {
    if (payload.draft_id === replyOf(id).draft?.id) refresh().catch((e) => changeReply(id, { error: errorText(e) }));
  });
  return () => {
    readers.delete(reader);
    void listening.then((stop) => stop());
  };
}

export function useReply(id: string): Reply {
  const subscribe = useCallback((reader: () => void) => follow(id, reader), [id]);
  return useSyncExternalStore(subscribe, () => replyOf(id));
}

function unsavedText(id: string, saved: string | null) {
  const { draft, typed, isSending } = replyOf(id);
  return draft && !isSending && typed !== null && typed !== saved ? { draftId: draft.id, text: typed } : null;
}

async function storeTyped(id: string): Promise<void> {
  try {
    let next = unsavedText(id, replyOf(id).draft?.edited_text ?? null);
    while (next) {
      const draft = await p3.draftSaveEdit(next.draftId, next.text);
      changeReply(id, { draft });
      next = unsavedText(id, next.text);
    }
  } catch (e) {
    changeReply(id, { error: `Your text is not saved: ${errorText(e)}` });
  }
}

function saveTyped(id: string): Promise<void> {
  const running = saving.get(id);
  if (running) return running;
  const save = storeTyped(id).finally(() => saving.delete(id));
  saving.set(id, save);
  return save;
}

export function typeReply(id: string, text: string): void {
  changeReply(id, { typed: text, changes: replyOf(id).changes + 1, error: null });
  void saveTyped(id);
}

export function showEarlierText(id: string, shown: string): void {
  const [last, ...older] = replyOf(id).earlier;
  if (last === undefined) return;
  changeReply(id, { earlier: [...older, shown].filter((text) => text.trim()) });
  typeReply(id, last);
}

export async function writeReply(id: string, shown: string, instruction: "regenerate" | null, onModelProblem?: (problem: ModelProblem) => void): Promise<void> {
  const { draft, changes, writingFrom } = replyOf(id);
  if (!draft || writingFrom !== null) return;
  const isUntouched = () => replyOf(id).changes === changes;
  changeReply(id, { writingFrom: changes, error: null });
  try {
    await saveTyped(id);
    const written = await enqueueGeneration(async () => (isUntouched() ? p3.draftGenerate(draft.id, instruction, null) : null));
    if (!written) return;
    const earlier = shown.trim() ? [shown, ...replyOf(id).earlier] : replyOf(id).earlier;
    changeReply(id, isUntouched() ? { draft: written, typed: null, earlier } : { draft: written });
    await saveTyped(id);
  } catch (e) {
    const problem = await p3.completionStatus().then((c) => c.drafting_problem, () => null);
    if (problem && onModelProblem) onModelProblem(problem);
    else changeReply(id, { error: problem?.message ?? errorText(e) });
  } finally {
    changeReply(id, { writingFrom: null });
  }
}

interface FirstText {
  shown: string | null;
  canWrite: boolean;
  onModelProblem?: (problem: ModelProblem) => void;
}

export async function openReply(id: string, open: OpenDraft, { shown, canWrite, onModelProblem }: FirstText): Promise<void> {
  try {
    const draft = await open();
    changeReply(id, { ...withDraft(draft), error: replyOf(id).draft ? replyOf(id).error : null });
    const { typed, writingFrom } = replyOf(id);
    if (typed !== null) return await saveTyped(id);
    if (writingFrom !== null || textOf(replyOf(id), shown).trim()) return;
    if (draft.variants.length > 0) changeReply(id, { draft: await p3.draftSelectVariant(draft.id, draft.variants[0].id) });
    else if (canWrite) await writeReply(id, "", null, onModelProblem);
  } catch (e) {
    changeReply(id, { error: errorText(e) });
  }
}

export async function sendReply(id: string, { text, mode, alsoLike }: Confirmed, open: OpenDraft, onChanged: () => void): Promise<void> {
  if (replyOf(id).isSending) return;
  changeReply(id, { isSending: true, typed: text, error: null });
  try {
    const { id: draftId } = replyOf(id).draft ?? (await open());
    changeReply(id, { draft: await p3.draftSaveEdit(draftId, text) });
    await enqueueSend(async () => {
      await p3.publishDraft(draftId, text, mode, alsoLike);
      onChanged();
      await waitUntilDraftSettles(draftId, () => p3.draftGet(draftId));
    });
    changeReply(id, { ...withDraft(await p3.draftGet(draftId)), isSending: false });
    onChanged();
  } catch (e) {
    changeReply(id, { isSending: false, error: errorText(e) });
  }
}

function isGoingOut({ isSending, draft }: Reply): boolean {
  return isSending || replyInFlight(draft?.status);
}

function hasOwnText({ typed, draft }: Reply): boolean {
  const text = (typed ?? draft?.edited_text ?? "").trim();
  const given = draft ? [draft.initial_text, ...draft.variants.map((variant) => variant.text)] : [];
  return text !== "" && !given.some((idea) => idea.trim() === text);
}

export function skipReply(id: string, skip: () => void): void {
  const reply = replyOf(id);
  if (isGoingOut(reply)) return;
  if (hasOwnText(reply) && reply.draft?.status !== "unconfirmed") changeReply(id, { isAskingToSkip: true });
  else skip();
}
