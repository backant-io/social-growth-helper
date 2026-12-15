import { act } from "react";
import { createRoot } from "react-dom/client";
import { beforeEach, expect, it, vi } from "vitest";
const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => () => undefined }) }));
import { ReplyBox } from "./phase3/ReplyBox";
import { ComposeView } from "./pages/creator/ComposeView";

const w = window as unknown as Record<string, unknown>;
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;
w.__TAURI_INTERNALS__ = {}; w.isTauri = true; (globalThis as Record<string, unknown>).isTauri = true;
const settle = () => act(async () => { for (let i = 0; i < 30; i++) await new Promise((r) => setTimeout(r, 1)); });
async function show(node: React.ReactNode) {
  const el = document.createElement("div"); document.body.append(el);
  await act(async () => createRoot(el).render(node)); await settle(); return el;
}
const press = async (el: ParentNode, label: string, nth = 0) => {
  const b = [...el.querySelectorAll("button")].filter((x) => x.textContent?.trim() === label)[nth];
  if (!b) throw new Error(`no button ${label} in: ${(el as HTMLElement).textContent}`);
  await act(async () => b.click()); await settle();
};
beforeEach(() => { invoke.mockReset(); document.body.innerHTML = ""; localStorage.clear(); });

it("post again keeps a quote a quote after a restart", async () => {
  const d: Record<string, unknown> = { id: "d1", evaluation_id: "e1", status: "unconfirmed", actions: ["quote"], kind: "quote", edited_text: "my words", variants: [], steps: [], error_message: null, published_url: null,
    unknown_result: { draft_id: "d1", what: "your quote", look_url: "https://example.invalid" } };
  let sentAs: unknown = null;
  invoke.mockImplementation(async (cmd: string, a: Record<string, unknown>) => {
    if (cmd === "publish_is_not_on_x") { d.status = "draft"; d.unknown_result = null; return; }
    if (cmd === "draft_set_actions") d.actions = a.actions;
    if (cmd === "draft_check") return [];
    if (cmd === "publish_draft") { sentAs = d.actions; d.status = "queued_for_publish"; return; }
    return { ...d };
  });
  const item = { evaluation_id: "e1", draft_text: "my words", draft_status: "unconfirmed", post: {} } as never;
  const el = await show(<ReplyBox item={item} canDraft={false} onDismiss={() => undefined} onChanged={() => undefined} mode="reply" />);
  await press(el, "It is not on X, post again");
  expect(sentAs).toEqual(["quote"]);
});

it("an own post from the queue that did not post stays visible", async () => {
  const d = { id: "d1", viral_format_id: null, batch_id: null, topic_seed: "", initial_text: "my own post", edited_text: "my own post", edit_distance: 0, media_paths: [], model_used: "m", status: "draft", similarity: null, published_url: null, error_message: null as string | null, user_approved_at: null, published_at: null, created_at: "", unknown_result: null };
  let queued = true;
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "formats_list") return [{ id: "f1", name: "F", hook_formula: "h", skeleton: "s", status: "active", observation_count: 1, recent_sightings: 0, personal_win_rate: null, observed_win_rate: null }];
    if (cmd === "creator_drafts") return [{ ...d }];
    if (cmd === "creator_get_settings") return { similarity_threshold: 0.5, max_chars: 280, thread_delay_sec: 0 };
    if (cmd === "creator_queue_list") return queued ? [{ id: "q1", draft_id: "d1", scheduled_for: null, position: 1, created_at: "", thread_id: null, thread_index: null, draft: { ...d } }] : [];
    if (cmd === "creator_publish") { d.status = "failed"; d.error_message = "The X window is not open."; queued = false; return { ...d }; }
    if (cmd === "creator_best_time") throw new Error("none");
    return [];
  });
  const el = await show(<ComposeView locked={false} pendingPosts={0} request={null} onRequestHandled={() => undefined} onFindViral={() => undefined} onCreateTemplates={() => undefined} onWatchReplies={() => undefined} />);
  if (!document.body.textContent?.includes("my own post")) throw new Error("setup: " + el.textContent + JSON.stringify(invoke.mock.calls));
  await press(document.body, "Post");
  const n = [...document.querySelectorAll("button")].filter((x) => x.textContent?.trim() === "Post").length;
  await press(document.body, "Post", n - 1);
  expect(invoke.mock.calls.map((c) => c[0])).toContain("creator_publish");
  expect(document.body.textContent).toMatch(/Didn't post/);
});

for (const pending of [0, 3]) it(`an unknown own post is visible without templates, pending posts ${pending}`, async () => {
  const d = { id: "d1", edited_text: "my own post", media_paths: [], status: "unconfirmed", similarity: null, error_message: null, unknown_result: { draft_id: "d1", what: "your own post", look_url: "https://example.invalid" } };
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "creator_drafts") return [d];
    if (cmd === "creator_get_settings") return { similarity_threshold: 0.5, max_chars: 280, thread_delay_sec: 0 };
    return [];
  });
  await show(<ComposeView locked={false} pendingPosts={pending} request={null} onRequestHandled={() => undefined} onFindViral={() => undefined} onCreateTemplates={() => undefined} onWatchReplies={() => undefined} />);
  expect(document.body.textContent).toMatch(/Is it on X/);
});
