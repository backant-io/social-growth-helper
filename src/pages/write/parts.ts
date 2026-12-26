import { canEdit } from "../../lib/creator";
import type { OgcDraft } from "../../lib/types";

export interface Part {
  key: number;
  place: number;
  text: string;
  media: string[];
  draft: OgcDraft | null;
  given: { version: string; text: string } | null;
}

let lastKey = 0;

export function newPart(text = "", more: Partial<Pick<Part, "place" | "media" | "draft" | "given">> = {}): Part {
  const key = ++lastKey;
  return { key, place: key, text, media: [], draft: null, given: null, ...more };
}

export const partOf = (draft: OgcDraft): Part => newPart(draft.edited_text, { draft, media: draft.media_paths });

export const isPosted = ({ draft }: Part) => draft?.status === "published";
export const isStarted = ({ status }: OgcDraft) => !canEdit(status);
export const hasContent = ({ text, media }: Part) => text.trim() !== "" || media.length > 0;
export const isOwnText = (part: Part) => hasContent(part) && part.text !== part.given?.text;
export const isAllPosted = (parts: Part[]) => parts.some(isPosted) && parts.every((part) => isPosted(part) || !hasContent(part));
export const isSameMedia = (some: string[], other: string[]) => some.length === other.length && some.every((path, index) => path === other[index]);
export const isStored = ({ draft, text, media }: Part) => draft !== null && draft.edited_text === text && isSameMedia(draft.media_paths, media);
export const isNewerThanStored = (part: Part) => part.draft !== null && !isStored(part);

export const keysOf = (parts: Part[]) => new Set(parts.map(({ key }) => key));
export const draftsOf = (parts: Part[]): OgcDraft[] => parts.flatMap(({ draft }) => draft ?? []);

export function afterPublishing(parts: Part[]): Part[] {
  const newer = parts.filter((part) => isPosted(part) && !isStored(part) && hasContent(part)).map(({ text, media }) => newPart(text, { media }));
  const left = isAllPosted(parts) ? [] : parts.map((part) => (isPosted(part) && part.draft ? { ...part, text: part.draft.edited_text, media: part.draft.media_paths } : part));
  const next = [...left, ...newer];
  return next.length ? next : [newPart()];
}

function isIn(texts: Part[][], part: Part): boolean {
  return texts.flat().some((other) => other.key === part.key && other.text === part.text && isSameMedia(other.media, part.media));
}

export function withFieldText(texts: Part[][], field: Part[]): Part[][] {
  const keys = keysOf(field);
  const others = texts.filter((text) => !text.every(({ key }) => keys.has(key)));
  return field.some((part) => isOwnText(part) && !isIn(others, part)) ? [...others, field] : others;
}

export function withoutParts(texts: Part[][], parts: Part[]): Part[][] {
  const keys = keysOf(parts);
  const taken = new Set(draftsOf(parts).map(({ id }) => id));
  const asNewDraft = (part: Part) => (part.draft && taken.has(part.draft.id) ? { ...part, draft: null } : part);
  return texts.map((text) => text.filter(({ key }) => !keys.has(key)).map(asNewDraft)).filter((text) => text.length > 0);
}
