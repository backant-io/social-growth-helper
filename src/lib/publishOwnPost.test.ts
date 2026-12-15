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

describe("publishing an own post", () => {
  it("shows the stored result when the publish command fails", async () => {
    const stored: OgcDraft = { ...draft, status: "unconfirmed" };
    const result = await publishOwnPost({ publish: () => Promise.reject(new Error("Chrome did not start")), drafts: () => Promise.resolve([stored]) }, draft);
    expect(result).toEqual({ draft: stored, error: "Chrome did not start" });
  });

  it("keeps the reason when the stored result cannot be read", async () => {
    const result = await publishOwnPost({ publish: () => Promise.reject(new Error("no Chrome")), drafts: () => Promise.reject(new Error("no database")) }, draft);
    expect(result).toEqual({ draft, error: "no Chrome" });
  });

  it("gives the new draft when the command works", async () => {
    const posted: OgcDraft = { ...draft, status: "published" };
    const result = await publishOwnPost({ publish: () => Promise.resolve(posted), drafts: () => Promise.resolve([]) }, draft);
    expect(result).toEqual({ draft: posted, error: null });
  });
});
