import { firstHourLine, type FirstHourPost, type Suggestion, type WhatWorked } from "./growth";
import type { FormatRecord, PostQueueItem } from "./types";

export type CreatorPlace = "first-hour" | "viral" | "library" | "research" | "profiles" | "dms";

export const CREATOR_PLACES: Array<{ id: CreatorPlace; label: string }> = [
  { id: "first-hour", label: "First hour" },
  { id: "viral", label: "Viral posts" },
  { id: "library", label: "Library" },
  { id: "research", label: "Research" },
  { id: "profiles", label: "Profiles" },
  { id: "dms", label: "DMs" },
];

export type NextKind = "first-hour" | "queue" | "saves" | "viral" | "pattern" | "pick" | "cold" | "write";

export type NextTarget =
  | { type: "place"; place: CreatorPlace }
  | { type: "queue" }
  | { type: "saves" }
  | { type: "templates" }
  | { type: "pattern"; formatId: string | null }
  | { type: "pick"; pickId: string }
  | { type: "find-viral" }
  | { type: "write" };

export interface NextChoice {
  kind: NextKind;
  key: string;
  line: string;
  action: string;
  target: NextTarget;
}

export interface QuietHint {
  text: string;
  place: CreatorPlace;
}

export interface NextInput {
  hot: FirstHourPost | null;
  queue: PostQueueItem[];
  saveCount: number;
  writeIdle: boolean;
  pendingViral: number;
  whatWorked: WhatWorked | null;
  formats: FormatRecord[];
  pick: { id: string } | null;
  pickCount: number;
  profile: Suggestion | null;
  now?: number;
}

export function queueIsDue(items: PostQueueItem[], now: number = Date.now()): boolean {
  return items.some((item) => {
    if (!item.scheduled_for) return true;
    const t = Date.parse(item.scheduled_for);
    return !Number.isNaN(t) && t <= now;
  });
}

export function usablePattern(data: WhatWorked | null, formats: FormatRecord[]): { text: string; formatId: string | null; formatName: string | null } | null {
  if (!data) return null;
  const pattern = data.patterns.find((p) => p.text.trim()) ?? null;
  if (!pattern) return null;
  const format = pattern.template_id ? (formats.find((f) => f.id === pattern.template_id) ?? null) : null;
  return { text: pattern.text.trim(), formatId: format?.id ?? pattern.template_id, formatName: format?.name ?? null };
}

export function chooseNext(input: NextInput): NextChoice {
  const now = input.now ?? Date.now();
  if (input.hot) {
    return {
      kind: "first-hour",
      key: `first-hour:${input.hot.post.id}:${input.hot.waiting}`,
      line: firstHourLine(input.hot, now),
      action: "Answer replies →",
      target: { type: "place", place: "first-hour" },
    };
  }
  if (queueIsDue(input.queue, now)) {
    return {
      kind: "queue",
      key: `queue:${input.queue.map((q) => q.id).join(",")}`,
      line: "A queued post is ready",
      action: "Open queue",
      target: { type: "queue" },
    };
  }
  if (input.saveCount > 0 && input.writeIdle) {
    return {
      kind: "saves",
      key: `saves:${input.saveCount}`,
      line: input.saveCount === 1 ? "1 saved draft" : `${input.saveCount} saved drafts`,
      action: "Open saved drafts",
      target: { type: "saves" },
    };
  }
  if (input.pendingViral > 0) {
    return {
      kind: "viral",
      key: `viral:${input.pendingViral}`,
      line: `${input.pendingViral} viral ${input.pendingViral === 1 ? "post" : "posts"} ready to learn from`,
      action: "Create templates",
      target: { type: "templates" },
    };
  }
  const pattern = usablePattern(input.whatWorked, input.formats);
  if (pattern) {
    return {
      kind: "pattern",
      key: `pattern:${pattern.text}`,
      line: pattern.text,
      action: pattern.formatName ? `Write from ${pattern.formatName}` : "Try this pattern",
      target: { type: "pattern", formatId: pattern.formatId },
    };
  }
  if (input.pick) {
    return {
      kind: "pick",
      key: `pick:${input.pick.id}`,
      line: "A post picked for you",
      action: "Open Library",
      target: { type: "pick", pickId: input.pick.id },
    };
  }
  if (input.formats.length === 0) {
    return {
      kind: "cold",
      key: "cold",
      line: "Find viral formats or write a template",
      action: "Find viral formats",
      target: { type: "find-viral" },
    };
  }
  return {
    kind: "write",
    key: "write",
    line: "Pick a template and write",
    action: "Pick a template",
    target: { type: "write" },
  };
}

export function quieterNext(input: NextInput, next: NextChoice): QuietHint[] {
  const hints: QuietHint[] = [];
  if (next.kind !== "pick" && input.pickCount > 0) {
    hints.push({
      text: input.pickCount === 1 ? "1 post picked for you" : `${input.pickCount} posts picked for you`,
      place: "library",
    });
  }
  if (input.profile) {
    const niche = input.profile.niches[0];
    hints.push({
      text: niche ? `@${input.profile.handle} fits ${niche}` : `@${input.profile.handle}`,
      place: "profiles",
    });
  }
  return hints.slice(0, 2);
}

export function composeWriteIdle(raw: string | null): boolean {
  if (!raw) return true;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return true;
    const step = "step" in parsed ? parsed.step : null;
    const batchIds = "batchIds" in parsed ? parsed.batchIds : null;
    return step !== "batch" || !Array.isArray(batchIds) || batchIds.length === 0;
  } catch {
    return true;
  }
}
