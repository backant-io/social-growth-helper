import { describe, expect, it } from "vitest";
import { createMockCreator } from "./creatorMock";
import { ASSIST_LABELS, assistProducesEditableDraftsOnly, isEditableAssistDraft } from "./contentAssist";
import type { OgcDraft } from "./types";

const draft = (over: Partial<OgcDraft> = {}): OgcDraft => ({
  id: "d1",
  viral_format_id: "f1",
  batch_id: "b",
  topic_seed: "Hook ideas",
  initial_text: "hello",
  edited_text: "hello",
  edit_distance: 0,
  media_paths: [],
  model_used: "m",
  status: "variant",
  similarity: null,
  published_url: null,
  error_message: null,
  user_approved_at: null,
  published_at: null,
  created_at: "",
  ...over,
});

describe("Content AI assist", () => {
  it("names the template-first helpers", () => {
    expect(ASSIST_LABELS.hooks).toBe("Hook ideas");
    expect(ASSIST_LABELS.thread_outline).toBe("Thread outline");
    expect(ASSIST_LABELS.rewrite).toBe("Edit assist");
  });

  it("treats assist output as editable drafts, never as published", () => {
    expect(isEditableAssistDraft(draft())).toBe(true);
    expect(isEditableAssistDraft(draft({ status: "draft" }))).toBe(true);
    expect(isEditableAssistDraft(draft({ status: "published", published_at: "t", published_url: "https://x.com/a/1" }))).toBe(false);
    expect(isEditableAssistDraft(draft({ status: "publishing" }))).toBe(false);
  });

  it("generates draft text but does not post without confirm", async () => {
    const api = createMockCreator();
    const formats = await api.formats("working", false);
    const formatId = formats[0].id;

    let published = 0;
    const realPublish = api.publish.bind(api);
    api.publish = async (id, expected, expectedMedia) => {
      published += 1;
      return realPublish(id, expected, expectedMedia);
    };

    const hooks = await api.assist(formatId, "hooks", "shipping weekly");
    expect(assistProducesEditableDraftsOnly(hooks)).toBe(true);
    expect(hooks.drafts.every((d) => d.topic_seed === "Hook ideas")).toBe(true);

    const outline = await api.assist(formatId, "thread_outline", "pricing");
    expect(assistProducesEditableDraftsOnly(outline)).toBe(true);
    expect(outline.drafts[0].edited_text).toMatch(/^1\./);

    const rewrite = await api.assist(formatId, "rewrite", "", "Unpopular opinion: hustle is wrong.");
    expect(assistProducesEditableDraftsOnly(rewrite)).toBe(true);

    expect(published).toBe(0);
    const listed = await api.drafts();
    expect(listed.some((d) => d.status === "published")).toBe(false);

    // Publishing still requires an explicit publish call after the user confirms.
    await api.publish(hooks.drafts[0].id, hooks.drafts[0].edited_text, []);
    expect(published).toBe(1);
  });
});
