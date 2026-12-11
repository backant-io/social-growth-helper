import { inTauri } from "./api";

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
}

export interface ResearchApi {
  last(): Promise<ResearchRun | null>;
  run(topic: string): Promise<ResearchRun>;
  addMeta(runId: string, index: number): Promise<ResearchRun>;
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
  addMeta: (runId, index) => call("research_add_meta", { runId, index }),
};

export function createMockResearch(): ResearchApi {
  let current: ResearchRun | null = null;
  return {
    last: async () => current,
    run: async (topic) => {
      const terms = topic
        .split(",")
        .map((t) => t.trim().toLowerCase())
        .filter(Boolean);
      current = {
        id: `run-${Date.now()}`,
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
      };
      return current;
    },
    addMeta: async (runId, index) => {
      if (!current || current.id !== runId) throw new Error("That research run is gone. Run research again.");
      if (!current.added.includes(index)) current = { ...current, added: [...current.added, index] };
      return current;
    },
  };
}

let mockInstance: ResearchApi | null = null;

export function researchApi(): ResearchApi {
  if (inTauri()) return tauriResearch;
  mockInstance ??= createMockResearch();
  return mockInstance;
}
