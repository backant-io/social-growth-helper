import type { Generated, OgcDraft } from "../../lib/types";
import { asNewDraft, draftsOf, newPart, withoutParts, type Part } from "./parts";

export interface Source {
  handle: string | null;
  text: string;
}

export interface WriteStart {
  label: string;
  source: Source | null;
  asThread: boolean;
  place?: number;
  wish?: string;
  make: (wish: string) => Promise<Generated>;
}

interface OpenVersions {
  start: WriteStart;
  mine: Part[][];
}

type OwnTexts = { kind: "kept"; mine: Part[][] };
type ClosedList = OwnTexts | ({ kind: "ready"; drafts: OgcDraft[] } & OpenVersions) | ({ kind: "failed"; reason: string } & OpenVersions);

export type Versions = { kind: "none" } | ({ kind: "writing" } & OpenVersions) | ClosedList;
export type Removed = { kind: "part" | "all"; parts: Part[] } | { kind: "list"; versions: ClosedList };

export interface Work {
  parts: Part[];
  versions: Versions;
  removed: Removed[];
}

export const ownTextsOf = (versions: Versions) => (versions.kind === "none" ? [] : versions.mine);
const versionsOf = (versions: Versions) => (versions.kind === "ready" ? versions.drafts : []);

export function draftsIn({ parts, versions, removed }: Work): OgcDraft[] {
  const inList = (list: Versions) => [...draftsOf(ownTextsOf(list).flat()), ...versionsOf(list)];
  return [...draftsOf(parts), ...inList(versions), ...removed.flatMap((entry) => (entry.kind === "list" ? inList(entry.versions) : draftsOf(entry.parts)))];
}

export function without(versions: Versions, parts: Part[]): Versions {
  if (versions.kind === "none") return versions;
  const mine = withoutParts(versions.mine, parts);
  if (versions.kind === "kept") return mine.length ? { kind: "kept", mine } : { kind: "none" };
  const ids = new Set(parts.flatMap(({ draft, given }) => [draft?.id, given?.version]));
  return versions.kind === "ready" ? { ...versions, mine, drafts: versions.drafts.filter(({ id }) => !ids.has(id)) } : { ...versions, mine };
}

export function asClosed(versions: Exclude<Versions, { kind: "none" }>): ClosedList {
  return versions.kind === "writing" ? { kind: "kept", mine: versions.mine } : versions;
}

export function eachPart({ parts, versions, removed }: Work, change: (part: Part) => Part): Work {
  const inTexts = (mine: Part[][]) => mine.map((text) => text.map(change));
  return {
    parts: parts.map(change),
    versions: versions.kind === "none" ? versions : { ...versions, mine: inTexts(versions.mine) },
    removed: removed.map((entry) => (entry.kind === "list" ? { kind: "list", versions: { ...entry.versions, mine: inTexts(entry.versions.mine) } } : { ...entry, parts: entry.parts.map(change) })),
  };
}

export function withoutDrafts(work: Work, gone: Set<string>): Work {
  const isHere = ({ id }: OgcDraft) => !gone.has(id);
  const { parts, versions, removed } = eachPart(work, (part) => (part.draft && !isHere(part.draft) ? { ...part, draft: null } : part));
  const left = (list: ClosedList): ClosedList => {
    if (list.kind !== "ready") return list;
    const drafts = list.drafts.filter(isHere);
    return drafts.length ? { ...list, drafts } : { kind: "kept", mine: list.mine };
  };
  return { parts, versions: versions.kind === "none" ? versions : withoutFieldText(left(asClosed(versions)), parts), removed: removed.map((entry) => (entry.kind === "list" ? { kind: "list", versions: left(entry.versions) } : entry)) };
}

function withoutFieldText(list: ClosedList, field: Part[]): Versions {
  if (list.kind !== "kept") return list;
  const isInField = (part: Part) => field.some(({ key, text }) => key === part.key && text === part.text);
  const mine = list.mine.filter((text) => !text.every(isInField));
  return mine.length ? { kind: "kept", mine } : { kind: "none" };
}

export const withNewDrafts = (removed: Removed[], takenBy: Part[]) => eachPart({ parts: [], versions: { kind: "none" }, removed }, asNewDraft(takenBy)).removed;

interface SavedDraft {
  id: string;
  isMediaKnown: boolean;
}

export interface SavedWork extends Work {
  draftOf: Map<number, SavedDraft>;
}

const isObject = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null;
const listOf = (value: unknown): unknown[] => (Array.isArray(value) ? value : []);
const isText = (value: unknown) => typeof value === "string";

export function readWork(raw: string | null): SavedWork {
  const draftOf: SavedWork["draftOf"] = new Map();
  const readPart = (value: unknown): Part[] => {
    if (!isObject(value) || typeof value.text !== "string") return [];
    const { text, key, place, media, draftId } = value;
    const identity = typeof key === "number" && typeof place === "number" ? { key, place } : {};
    const part = newPart(text, { ...identity, media: listOf(media).filter(isText) });
    if (typeof draftId === "string") draftOf.set(part.key, { id: draftId, isMediaKnown: Array.isArray(media) });
    return [part];
  };
  const readParts = (value: unknown) => listOf(value).flatMap(readPart);
  const readTexts = (value: unknown) => listOf(value).map(readParts).filter((text) => text.length > 0);
  const readRemoved = (value: unknown): Removed[] => {
    if (!isObject(value)) return [];
    if (value.kind === "part" || value.kind === "all") return [{ kind: value.kind, parts: readParts(value.parts) }];
    return [{ kind: "list", versions: { kind: "kept", mine: readTexts(value.mine) } }];
  };

  const saved: unknown = raw ? JSON.parse(raw) : null;
  const work = isObject(saved) && !Array.isArray(saved) ? saved : { parts: saved };
  const parts = readParts(work.parts);
  const mine = readTexts(work.mine);
  const removed = listOf(work.removed).flatMap(readRemoved);
  return { parts: parts.length ? parts : [newPart()], versions: { kind: "none" }, removed: mine.length ? [...removed, { kind: "list", versions: { kind: "kept", mine } }] : removed, draftOf };
}

export function writeWork({ parts, versions, removed }: Work): string {
  const savePart = ({ key, place, text, media, draft }: Part) => ({ key, place, text, media, draftId: draft?.id ?? null });
  const saveTexts = (mine: Part[][]) => mine.map((text) => text.map(savePart));
  return JSON.stringify({
    parts: parts.map(savePart),
    mine: saveTexts(ownTextsOf(versions)),
    removed: removed.map((entry) => (entry.kind === "list" ? { kind: "list", mine: saveTexts(entry.versions.mine) } : { ...entry, parts: entry.parts.map(savePart) })),
  });
}
