import { describe, expect, it } from "vitest";
import { publishOwnPost } from "./publishOwnPost";
import type { OgcDraft } from "./types";

const draft: OgcDraft = {
  id: "d1",
  viral_format_id: null,
  batch_id: null,
  topic_seed: "",
  initial_text: "hello",
  edited_text: "hello",
  edit_distance: 0,
  media_paths: [],
  model_used: "m",
  status: "draft",
  similarity: null,
  published_url: null,
  error_message: null,
  user_approved_at: null,
  published_at: null,
  created_at: "",
};

const refuse = () => Promise.reject(new Error("the wrong command"));

describe("publishing an own post", () => {
  it("shows the stored result when the publish command fails", async () => {
    const stored: OgcDraft = { ...draft, status: "unconfirmed" };
    const result = await publishOwnPost({ publish: () => Promise.reject(new Error("Chrome did not start")), publishThread: refuse, drafts: async () => [stored] }, [draft]);
    expect(result).toEqual({ drafts: [stored], error: "Chrome did not start" });
  });

  it("keeps the reason when the stored result cannot be read", async () => {
    const result = await publishOwnPost({ publish: () => Promise.reject(new Error("no Chrome")), publishThread: refuse, drafts: () => Promise.reject(new Error("no database")) }, [draft]);
    expect(result).toEqual({ drafts: [draft], error: "no Chrome" });
  });

  it("gives the new draft when the command works", async () => {
    const posted: OgcDraft = { ...draft, status: "published" };
    const result = await publishOwnPost({ publish: async () => posted, publishThread: refuse, drafts: async () => [] }, [draft]);
    expect(result).toEqual({ drafts: [posted], error: null });
  });

  it("sends a thread one time, with the exact text and media of each part", async () => {
    const calls: unknown[] = [];
    const parts = [draft, { ...draft, id: "d2", edited_text: "part two", media_paths: ["/tmp/a.png"] }];
    const publishThread = async (ids: string[], texts: string[], media: string[][]) => {
      calls.push([ids, texts, media]);
      return parts;
    };
    await publishOwnPost({ publish: refuse, publishThread, drafts: async () => [] }, parts);
    expect(calls).toEqual([[["d1", "d2"], ["hello", "part two"], [[], ["/tmp/a.png"]]]]);
  });
});
