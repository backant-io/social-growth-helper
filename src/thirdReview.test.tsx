import { act } from "react";
import { createRoot } from "react-dom/client";
import { beforeEach, expect, it, vi } from "vitest";
const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const { events } = vi.hoisted(() => ({ events: new Map<string, Set<(e: { payload: unknown }) => void>>() }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, handler: (e: { payload: unknown }) => void) => {
    const handlers = events.get(name) ?? new Set();
    events.set(name, handlers.add(handler));
    return () => handlers.delete(handler);
  },
}));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => () => undefined }) }));
import { forgetAllReplies } from "./phase3/replies";
import { ReplyBox } from "./phase3/ReplyBox";
import { RepliesPanel } from "./pages/inbox/RepliesPanel";
import { resetCompose } from "./pages/write/compose";
import { WritePage } from "./pages/write/WritePage";
import { NeedsAnswerStrip } from "./components/NeedsAnswerStrip";
import { RepeatQuestionModal } from "./components/RepeatQuestionModal";
import { refreshNeedsAnswer } from "./lib/needsAnswer";

const w = window as unknown as Record<string, unknown>;
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;
w.__TAURI_INTERNALS__ = {}; w.isTauri = true; (globalThis as Record<string, unknown>).isTauri = true;
const settle = () => act(async () => { for (let i = 0; i < 30; i++) await vi.dynamicImportSettled(); });
async function show(node: React.ReactNode) {
  const el = document.createElement("div"); document.body.append(el);
  await act(async () => createRoot(el).render(node)); await settle(); return el;
}
const press = async (el: ParentNode, label: string, nth = 0) => {
  const b = [...el.querySelectorAll("button")].filter((x) => x.textContent?.trim() === label)[nth];
  if (!b) throw new Error(`no button ${label} in: ${(el as HTMLElement).textContent}`);
  await act(async () => b.click()); await settle();
};
const emit = async (name: string, payload: unknown) => { await act(async () => events.get(name)?.forEach((handler) => handler({ payload }))); await settle(); };
beforeEach(() => { events.clear(); invoke.mockReset(); document.body.innerHTML = ""; localStorage.clear(); resetCompose(); });

for (const start of ["unconfirmed", "failed"]) it(`a ${start} quote goes out as a quote after a restart`, async () => {
  const d: Record<string, unknown> = { id: "d1", evaluation_id: "e1", status: start, actions: ["quote"], kind: "quote", edited_text: "my words", variants: [], steps: [], error_message: null, published_url: null,
    unknown_result: start === "failed" ? null : { draft_id: "d1", what: "your quote", look_url: "https://example.invalid", text_known: true, can_deny: true } };
  let sentAs: unknown = null;
  invoke.mockImplementation(async (cmd: string, a: Record<string, unknown>) => {
    if (cmd === "publish_is_not_on_x") { d.status = "failed"; d.unknown_result = null; return; }
    if (cmd === "publish_draft") { sentAs = a.confirmedMode; d.status = "published"; return; }
    return { ...d };
  });
  const item = { evaluation_id: "e1", draft_text: "my words", draft_status: start, post: {} } as never;
  const el = await show(<ReplyBox item={item} canDraft={false} onDismiss={() => undefined} onChanged={() => undefined} />);
  await press(el, start === "failed" ? "Try again" : "It is not on X, post again");
  expect(sentAs).toBe("quote");
  expect(invoke.mock.calls.map((c) => c[0])).not.toContain("draft_set_mode");
});

it("an own post from the queue that did not post stays visible", async () => {
  const d = { id: "d1", viral_format_id: null, batch_id: null, topic_seed: "", initial_text: "my own post", edited_text: "my own post", edit_distance: 0, media_paths: [], model_used: "m", status: "draft", similarity: null, published_url: null, error_message: null as string | null, user_approved_at: null, published_at: null, created_at: "", unknown_result: null };
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "formats_list") return [{ id: "f1", name: "F", hook_formula: "h", skeleton: "s", status: "active", observation_count: 1, recent_sightings: 0, personal_win_rate: null, observed_win_rate: null }];
    if (cmd === "creator_drafts") return [{ ...d }];
    if (cmd === "creator_get_settings") return { similarity_threshold: 0.5, max_chars: 280, thread_delay_sec: 0 };
    if (cmd === "creator_queue_list") return [{ id: "q1", draft_id: "d1", scheduled_for: null, position: 1, created_at: "", thread_id: null, thread_index: null, earlier_parts: [], draft: { ...d } }];
    if (cmd === "creator_publish") { d.status = "failed"; d.error_message = "The X window is not open."; return { ...d }; }
    if (cmd === "creator_best_time") throw new Error("none");
    return [];
  });
  const el = await show(<WritePage tab="queue" go={() => undefined} />);
  if (!document.body.textContent?.includes("my own post")) throw new Error("setup: " + el.textContent + JSON.stringify(invoke.mock.calls));
  await press(document.body, "Post");
  const n = [...document.querySelectorAll("button")].filter((x) => x.textContent?.trim() === "Post").length;
  await press(document.body, "Post", n - 1);
  expect(invoke.mock.calls.map((c) => c[0])).toContain("creator_publish");
  expect(document.body.textContent).toMatch(/Didn't post/);
});

const waiting = (over: Record<string, unknown>) => ({ draft_id: "d1", kind: "quote", handle: "naval", post_url: "https://example.invalid", text: "my words", media_paths: [], status: "failed", reason: "The X window is not open.", unknown_result: null, ...over });

async function openList(items: unknown[], published: unknown[]) {
  invoke.mockImplementation(async (cmd: string, a: Record<string, unknown>) => {
    if (cmd === "needs_answer") return items;
    if (cmd === "publish_draft" || cmd === "creator_publish") published.push([cmd, a]);
    return null;
  });
  const el = await show(<NeedsAnswerStrip />);
  await act(async () => refreshNeedsAnswer());
  if (items.length) await press(el, "Check");
  return el;
}

it("the list shows each unknown and failed post, and sends a quote as a quote only after a confirmation", async () => {
  const published: unknown[] = [];
  const unknown = { draft_id: "d2", what: "your own post", look_url: "https://example.invalid", text_known: false, can_deny: false };
  const el = await openList([waiting({}), waiting({ draft_id: "d2", kind: "post", handle: null, post_url: null, status: "unconfirmed", reason: null, unknown_result: unknown })], published);
  for (const part of ["2 posts did not go out or are not confirmed", "Quote of @naval", "Didn't post: The X window is not open.", "Own post", "The text can be different from the text on X."]) expect(el.textContent).toContain(part);
  expect(el.textContent).not.toContain("post again");
  await press(el, "Try again");
  expect(published).toEqual([]);
  await press(el, "Post");
  expect(published).toEqual([["publish_draft", { draftId: "d1", confirmedText: "my words", confirmedMode: "quote", alsoLike: false, repeatOk: false }]]);
});

it("an own post goes out from the list with the media that the dialog showed", async () => {
  const published: unknown[] = [];
  const el = await openList([waiting({ draft_id: "d2", kind: "post", handle: null, post_url: null, media_paths: ["/tmp/week.png"] })], published);
  await press(el, "Try again");
  await press(el, "Post");
  expect(published).toEqual([["creator_publish", { id: "d2", expectedText: "my words", expectedMedia: ["/tmp/week.png"], repeatOk: false }]]);
});

it("the strip is not there when nothing waits", async () => {
  expect((await openList([], [])).textContent).toBe("");
});

it("the queue shows best times also when it is empty", async () => {
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "creator_get_settings") return { similarity_threshold: 0.5, max_chars: 280, thread_delay_sec: 60 };
    if (cmd === "creator_best_time") {
      return { status: "insufficient", hours: [], sample_count: 0, span_days: 0, message: "Need about 2 weeks of replies or profile visits before we can suggest hours." };
    }
    return [];
  });
  const el = await show(<WritePage tab="queue" go={() => undefined} />);
  expect(el.textContent).toContain("The queue is empty");
  expect(el.textContent).toContain("Need about 2 weeks of replies or profile visits before we can suggest hours.");
});

it("the confirmation in the list shows the attached media", async () => {
  const el = await openList([waiting({ kind: "post", media_paths: ["/tmp/a.png", "/tmp/b.png"] })], []);
  await press(el, "Try again");
  expect(el.textContent).toContain("With 2 images");
});

const ownDraft = (over: Record<string, unknown>) => ({ id: "d1", viral_format_id: null, batch_id: null, topic_seed: "", initial_text: "my own post", edited_text: "my own post", edit_distance: 1, media_paths: [], model_used: "m", status: "unconfirmed", similarity: null, published_url: null, error_message: null, user_approved_at: null, published_at: null, created_at: "", unknown_result: null, ...over });

it("Write shows the new status after an answer in the list", async () => {
  let stored = ownDraft({});
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "creator_drafts") return [stored];
    if (cmd === "creator_get_settings") return { similarity_threshold: 0.5, max_chars: 280, thread_delay_sec: 0 };
    if (cmd === "growth_library_picked") return { picks: [], used_ai: false, message: null };
    if (cmd === "llm_list_providers" || cmd === "llm_list_task_routes") return [];
    return [];
  });
  localStorage.setItem("write.compose", JSON.stringify([{ text: "my own post", draftId: "d1" }]));
  const el = await show(<WritePage tab="write" go={() => undefined} />);
  const field = () => el.querySelector<HTMLTextAreaElement>('[aria-label="Post text"]')!;
  expect(field().value).toBe("my own post");
  expect(el.textContent).toContain("Not confirmed yet");
  stored = ownDraft({ status: "published", published_url: "https://x.com/me/status/9" });
  await emit("publish:update", { draft_id: "d1" });
  expect(el.textContent).not.toContain("Not confirmed yet");
  expect(field().value).toBe("");
});

it("an open reply box shows the new status after an answer in the list", async () => {
  const d: Record<string, unknown> = { id: "d1", evaluation_id: "e1", status: "unconfirmed", actions: ["reply"], kind: "reply", edited_text: "my words", variants: [], steps: [], error_message: null, published_url: null, unknown_result: null };
  invoke.mockImplementation(async () => ({ ...d }));
  const item = { evaluation_id: "e1", draft_text: "my words", draft_status: "unconfirmed", post: {} } as never;
  const el = await show(<ReplyBox item={item} canDraft={false} onDismiss={() => undefined} onChanged={() => undefined} />);
  expect(el.textContent).toContain("Not confirmed yet");
  Object.assign(d, { status: "published", published_url: "https://x.com/me/status/9" });
  await emit("publish:update", { draft_id: "d1" });
  expect(el.textContent).toContain("Posted");
  expect(el.querySelector('a[href="https://x.com/me/status/9"]')).not.toBeNull();
});

for (const [answer, calls] of [["Post again", [false, true]], ["Do not post", [false]]] as const) {
  it(`the same text goes out again only after a question: ${answer}`, async () => {
    const repeatOk: unknown[] = [];
    invoke.mockImplementation(async (cmd: string, a: Record<string, unknown>) => {
      if (cmd === "needs_answer") return [waiting({ kind: "post" })];
      if (cmd !== "creator_publish") return null;
      repeatOk.push(a.repeatOk);
      if (!a.repeatOk) throw "[ask:repeat] You already posted exactly this text: your own post of 2026-12-20 10:00 UTC. Post it again?";
      return null;
    });
    const el = await show(<><NeedsAnswerStrip /><RepeatQuestionModal /></>);
    await act(async () => refreshNeedsAnswer());
    await press(el, "Check");
    await press(el, "Try again");
    await press(el, "Post");
    expect(el.textContent).toContain("your own post of 2026-12-20 10:00 UTC. Post it again?");
    expect(el.textContent).not.toContain("[ask:repeat]");
    await press(el, answer);
    expect(repeatOk).toEqual(calls);
    expect(el.textContent?.includes("Not posted. The same text is already on X.")).toBe(answer === "Do not post");
  });
}

function inboxWithAFailedReply() {
  const drafts = [{ id: "d1", evaluation_id: null, status: "failed", actions: ["reply"], kind: "reply", initial_text: "", edited_text: "The first answer.", variants: [], steps: [], error_message: "The X window is not open.", published_url: null, unknown_result: null }];
  const live = () => drafts.find((d) => d.status !== "discarded");
  let status = "waiting";
  invoke.mockImplementation(async (cmd: string, a: Record<string, string>) => {
    const draft = drafts.find((d) => d.id === a?.draftId);
    if (cmd === "inbox_list") return [{ id: "in-7", draft_id: live()?.id ?? null, handle: "sara_demo", author_name: null, avatar_url: null, text: "Which one?", media: [], posted_at: null, url: "https://example.invalid", your_text: null, status }];
    if (cmd === "inbox_check") return 0;
    if (cmd === "inbox_dismiss") return void ((status = "dismissed"), live()!.status = "discarded");
    if (cmd === "inbox_restore") return void ((status = "waiting"), (drafts[0].status = "failed"));
    if (cmd === "needs_answer") return drafts.filter((d) => d.status === "failed").map((d) => waiting({ draft_id: d.id, kind: "reply", handle: "sara_demo", text: d.edited_text }));
    if (cmd === "completion_status") return { scoring: false, drafting: false, browser_navigation: true, drafting_problem: null, scoring_problem: null };
    if (cmd === "growth_first_hour_open_draft") return { ...(live() ?? drafts[drafts.push({ ...drafts[0], id: `d${drafts.length + 1}`, status: "draft", edited_text: "" }) - 1]) };
    if (cmd === "draft_discard") return void (draft!.status = "discarded");
    if (cmd === "draft_save_edit" && draft!.status === "discarded") throw "this draft is discarded and can no longer be changed";
    if (cmd === "draft_save_edit") draft!.edited_text = a.text;
    return draft ? { ...draft } : [];
  });
  return drafts;
}
const showInbox = () => show(<><NeedsAnswerStrip /><RepliesPanel go={() => undefined} onChanged={() => undefined} /></>);

it("Skip in the Inbox closes the failed reply and its bar, and Undo brings both back", async () => {
  forgetAllReplies();
  inboxWithAFailedReply();
  const el = await showInbox();
  expect(el.textContent).toContain("1 post did not go out");
  await act(async () => el.querySelector<HTMLButtonElement>('[aria-label="Skip this post"]')!.click());
  await settle();
  expect(el.querySelector("dialog")).toBeNull();
  expect(el.textContent).toContain("Nobody waits for you");
  expect(el.textContent).not.toContain("did not go out");
  await press(el, "Undo");
  await settle();
  expect(el.textContent).toContain("1 post did not go out");
  expect(el.querySelector("textarea")!.value).toBe("The first answer.");
});

it("an answer in the Inbox is saved after the user discarded the failed one in the bar", async () => {
  forgetAllReplies();
  const drafts = inboxWithAFailedReply();
  const el = await showInbox();
  await press(el, "Check");
  await press(el, "Discard");
  await emit("publish:update", { draft_id: "d1" });
  await press(el, "Close");
  const field = el.querySelector("textarea")!;
  expect(field.value).toBe("");
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(field, "A new answer.");
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await settle();
  expect(drafts.map((d) => [d.id, d.status, d.edited_text])).toEqual([["d1", "discarded", "The first answer."], ["d2", "draft", "A new answer."]]);
  expect(el.textContent).not.toContain("not saved");
});
