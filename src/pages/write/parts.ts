import { canEdit } from "../../lib/creator";
import { postLength } from "../../lib/postLength";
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

export function newPart(text = "", more: Partial<Omit<Part, "text">> = {}): Part {
  const key = more.key ?? lastKey + 1;
  lastKey = Math.max(lastKey, key);
  return { key, place: key, text, media: [], draft: null, given: null, ...more };
}

export const partOf = (draft: OgcDraft): Part => newPart(draft.edited_text, { draft, media: draft.media_paths });

export const isPosted = ({ draft }: Part) => draft?.status === "published";
export const isStarted = ({ status }: OgcDraft) => !canEdit(status);
export const hasContent = ({ text, media }: Pick<Part, "text" | "media">) => text.trim() !== "" || media.length > 0;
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

export function asNewDraft(takenBy: Part[]): (part: Part) => Part {
  const taken = new Set(draftsOf(takenBy).map(({ id }) => id));
  return (part) => (part.draft && taken.has(part.draft.id) ? { ...part, draft: null } : part);
}

export function withoutParts(texts: Part[][], parts: Part[]): Part[][] {
  const keys = keysOf(parts);
  return texts.map((text) => text.filter(({ key }) => !keys.has(key)).map(asNewDraft(parts))).filter((text) => text.length > 0);
}

export function placesAfter(place: number, parts: Part[], count: number): number[] {
  const next = Math.min(place + 1, ...parts.map((part) => part.place).filter((other) => other > place));
  return Array.from({ length: count }, (_, index) => place + ((next - place) * (index + 1)) / (count + 1));
}

function isTwin(part: Part, other: Part): boolean {
  return part.key === other.key || part.place === other.place || (part.draft !== null && part.draft.id === other.draft?.id);
}

export function putBack(field: Part[], removed: Part[]): Part[] {
  const parts = field.some(hasContent) ? [...field] : [];
  for (const part of removed) {
    const twins = parts.filter((other) => isTwin(part, other));
    if (twins.some((twin) => twin.text === part.text && isSameMedia(twin.media, part.media))) continue;
    parts.push(twins.length ? newPart(part.text, { media: part.media, place: placesAfter(part.place, parts, 1)[0] }) : part);
  }
  return parts.sort((a, b) => a.place - b.place);
}

const nameOf = (parts: unknown[], index: number) => (parts.length > 1 ? `Part ${index + 1}` : "The post");

export function whyNoText(parts: Pick<Part, "text" | "media">[]): string | null {
  const index = parts.findIndex((part) => hasContent(part) && !part.text.trim());
  return index < 0 ? null : `${nameOf(parts, index)} needs text. The app cannot post an image or a video alone.`;
}

export function whyNotPost(drafts: OgcDraft[], maxChars: number): string | null {
  const parts = drafts.map((draft) => ({ text: draft.edited_text, media: draft.media_paths, isOnX: draft.status === "published" }));
  const index = parts.findIndex(({ text, isOnX }) => !isOnX && postLength(text) > maxChars);
  return whyNoText(parts) ?? (index < 0 ? null : `${nameOf(parts, index)} has ${postLength(parts[index].text)} characters. The limit is ${maxChars}.`);
}
