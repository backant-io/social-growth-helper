import { inTauri } from "./api";
import { creatorApi } from "./creatorApi";
import type { FormatRecord } from "./types";

export interface ResearchBucket {
  label: string;
  top: number;
  top_size: number;
  rest: number;
  rest_size: number;
}

export interface ResearchFormat {
  name: string;
  structure: string;
  why: string;
}

export interface CommentMeta {
  name: string;
  pattern: string;
  when_to_use: string;
  why_it_works: string;
}

export interface ResearchRun {
  id: string;
  created_at: string;
  terms: string[];
  sample_size: number;
  top_size: number;
  buckets: ResearchBucket[];
  formats: ResearchFormat[];
  comment_metas: CommentMeta[];
  avoid: string[];
  added: number[];
  /** What the run weighed besides captured posts. Missing on runs stored before it existed. */
  learned_from?: LearnedFrom;
}

export interface LearnedFrom {
  own_posts: number;
  measured_replies: number;
  prior_runs: number;
}

/** A reply structure in the user's voice and how replies drafted with it did. */
export interface MetaStat {
  id: string;
  name: string;
  pattern: string;
  uses: number;
  measured: number;
  hits: number;
  hit_rate: number | null;
  suggest_retire: boolean;
  retired: boolean;
}

/** A Compose template the user posted with and its personal win rate. */
export interface TemplateStat {
  id: string;
  name: string;
  uses: number;
  win_rate: number | null;
  suggest_retire: boolean;
  retired: boolean;
}

export interface RunSummary {
  id: string;
  created_at: string;
  sample_size: number;
  formats: string[];
  avoid: string[];
}

export interface Learned {
  own_posts: number;
  early: boolean;
  patterns: string[];
  metas: MetaStat[];
  templates: TemplateStat[];
  runs: RunSummary[];
}

export type ResearchOutcome = { kind: "done"; run: ResearchRun } | { kind: "too_few_posts"; found: number };

export interface ResearchApi {
  last(): Promise<ResearchRun | null>;
  run(topic: string): Promise<ResearchOutcome>;
  template(runId: string, index: number): Promise<FormatRecord>;
  addMeta(runId: string, index: number): Promise<ResearchRun>;
  learned(): Promise<Learned>;
  retireMeta(id: string, retired: boolean): Promise<Learned>;
  retireTemplate(id: string, retired: boolean): Promise<Learned>;
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    throw new Error(typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e));
  }
}

const tauriResearch: ResearchApi = {
  last: () => call("research_last"),
  run: (topic) => call("research_run", { topic }),
  template: (runId, index) => call("research_template", { runId, index }),
  addMeta: (runId, index) => call("research_add_meta", { runId, index }),
  learned: () => call("research_learned"),
  retireMeta: (id, retired) => call("research_retire_meta", { id, retired }),
  retireTemplate: (id, retired) => call("research_retire_template", { id, retired }),
};

export function createMockResearch(): ResearchApi {
  let current: ResearchRun | null = null;
  const runs: RunSummary[] = [];
  let seq = 0;
  let metas: MetaStat[] = [
    { id: "m1", name: "Add the missing number", pattern: "Agree in a few words, then add [one concrete figure] the post left out.", uses: 9, measured: 6, hits: 4, hit_rate: 4 / 6, suggest_retire: false, retired: false },
    { id: "m2", name: "Agree and extend", pattern: "Agree with [claim], then add [a second point].", uses: 7, measured: 5, hits: 0, hit_rate: 0, suggest_retire: true, retired: false },
    { id: "m3", name: "Pointed question", pattern: "Ask the [follow-up question] the post leaves open.", uses: 2, measured: 1, hits: 1, hit_rate: null, suggest_retire: false, retired: false },
  ];
  let templates: TemplateStat[] = [
    { id: "t1", name: "Contrarian take", uses: 4, win_rate: 0.75, suggest_retire: false, retired: false },
    { id: "t2", name: "Question list", uses: 3, win_rate: 0, suggest_retire: true, retired: false },
  ];
  const learned = (): Learned => ({
    own_posts: 7,
    early: true,
    patterns: ["Posts with media reached 2.1x your usual.", "Question hooks did worse than statements."],
    metas,
    templates,
    runs: [...runs],
  });
  const retire = <T extends { id: string; retired: boolean; suggest_retire: boolean }>(list: T[], id: string, retired: boolean): T[] => {
    if (!list.some((x) => x.id === id)) throw new Error("That one no longer exists.");
    return list.map((x) => (x.id === id ? { ...x, retired, suggest_retire: retired ? false : x.suggest_retire } : x));
  };
  return {
    last: async () => current,
    run: async (topic) => {
      const terms = topic
        .split(",")
        .map((t) => t.trim().toLowerCase())
        .filter(Boolean);
      current = {
        id: `run-${Date.now()}-${++seq}`,
        created_at: new Date().toISOString(),
        terms: terms.length ? terms : ["local-first", "rust"],
        sample_size: 42,
        top_size: 9,
        buckets: [
          { label: "Opens with a number", top: 6, top_size: 9, rest: 7, rest_size: 33 },
          { label: "Has an image or video", top: 4, top_size: 9, rest: 8, rest_size: 33 },
          { label: "Asks for engagement", top: 0, top_size: 9, rest: 5, rest_size: 33 },
        ],
        formats: [
          { name: "Number-led lesson", structure: "Open with a specific [count] of [time spent], then one lesson per line.", why: "6 of the top 9 open with a number, against 7 of the other 33." },
          { name: "Contrarian claim + reason", structure: "Reject [common belief] in the first line, then give [one reason] and [the reframe].", why: "Claims people want to argue with draw replies and quotes." },
        ],
        comment_metas: [
          { name: "Add the missing number", pattern: "Agree in a few words, then add [one concrete figure] the post left out.", when_to_use: "Claims without data", why_it_works: "Gives the author something specific to answer." },
          { name: "Name the trade-off", pattern: "Accept [the core point], then name [the case where it flips].", when_to_use: "Confident opinions", why_it_works: "Adds a second view without arguing." },
        ],
        avoid: ["Asking readers to reply or repost. X removes that part of the score."],
        added: [],
        learned_from: { own_posts: 7, measured_replies: metas.reduce((n, m) => n + m.measured, 0), prior_runs: runs.length },
      };
      runs.unshift({ id: current.id, created_at: current.created_at, sample_size: current.sample_size, formats: current.formats.map((f) => f.name), avoid: current.avoid });
      return { kind: "done", run: current };
    },
    template: async (_runId, index) => {
      const format = current?.formats[index];
      if (!format) throw new Error("That format is gone. Run research again.");
      const known = (await creatorApi().formats("working", false)).find((f) => f.structural_pattern === format.structure);
      return known ?? creatorApi().createFormat({ name: format.name, archetype: "research", hook_formula: format.structure, structural_pattern: format.structure, skeleton: "{point}", slots: [{ key: "point", label: "The point", hint: "" }], media_hint: "text_only" });
    },
    addMeta: async (runId, index) => {
      if (!current || current.id !== runId) throw new Error("That research run is gone. Run research again.");
      if (!current.added.includes(index)) current = { ...current, added: [...current.added, index] };
      return current;
    },
    learned: async () => learned(),
    retireMeta: async (id, retired) => {
      metas = retire(metas, id, retired);
      return learned();
    },
    retireTemplate: async (id, retired) => {
      templates = retire(templates, id, retired);
      return learned();
    },
  };
}

let mockInstance: ResearchApi | null = null;

export function researchApi(): ResearchApi {
  if (inTauri()) return tauriResearch;
  mockInstance ??= createMockResearch();
  return mockInstance;
}
