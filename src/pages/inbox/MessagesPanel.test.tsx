import { beforeEach, describe, expect, it, vi } from "vitest";
import * as autoDmApiModule from "../../lib/autoDmApi";
import { createMockAutoDm, resetMockAutoDm } from "../../lib/autoDmMock";
import { p3 } from "../../phase3/api";
import { clearElementsOnly, clearScreen, find, press, settle, show, type } from "../../test/screen";
import { InboxPage } from "./InboxPage";

const page = <InboxPage tab="messages" go={() => undefined} onChanged={() => undefined} />;
let api: ReturnType<typeof createMockAutoDm>;

const connectAi = (drafting: boolean) => vi.spyOn(p3, "completionStatus").mockResolvedValue({ scoring: drafting, drafting, browser_navigation: drafting, drafting_problem: null, scoring_problem: null });

beforeEach(async () => {
  await clearScreen();
  resetMockAutoDm();
  api = createMockAutoDm();
  vi.spyOn(autoDmApiModule, "autoDmApi").mockImplementation(() => api);
  connectAi(true);
});

async function fill(handle: string, question: string) {
  await type(find("textbox", "To"), handle);
  await type(find("textbox", "What did they ask?"), question);
}

async function draftMessage() {
  await show(page);
  await press("button", "Turn on messages");
  await fill("@dana", "They asked for the checklist");
  await press("button", "Draft a message");
}

const messageTo = (handle: string) => find("textbox", `Message to @${handle}`) as HTMLTextAreaElement;
const alertText = () => document.querySelector("[role=alert]")?.textContent;

describe("messages", () => {
  it("are off until the user turns them on, with the rule for whom to write", async () => {
    await show(page);
    expect(document.body.textContent).toContain("Messages are off");
    expect(document.body.textContent).toContain("A like or a follow is not permission.");
    expect((await api.settings()).enabled).toBe(false);
  });

  it("sends the exact text only after the confirmation", async () => {
    const send = vi.spyOn(api, "send");
    await draftMessage();
    await type(find("textbox", "Message to @dana"), "Here is the checklist.");
    await press("button", "Send");
    const dialog = find("dialog", "Send this message?");
    expect(dialog.textContent).toContain("Here is the checklist.");
    expect(send).not.toHaveBeenCalled();
    await press("button", "Send", dialog);
    expect(send.mock.calls.map(([, text]) => text)).toEqual(["Here is the checklist."]);
    expect(document.body.textContent).toMatch(/(Confirmed|Sent) · @dana/);
  });

  it("keeps the handle and the reason when no message was drafted", async () => {
    await show(page);
    await press("button", "Turn on messages");
    const [handle, reason] = document.querySelectorAll<HTMLInputElement>("form input");
    await fill("not a handle", "They asked for the long checklist");
    await press("button", "Draft a message");
    expect(alertText()).toBe("Enter a valid @handle.");
    expect([handle.value, reason.value]).toEqual(["not a handle", "They asked for the long checklist"]);
    await type(handle, "@dana");
    await press("button", "Draft a message");
    expect([handle.value, reason.value]).toEqual(["", ""]);
  });

  const fields = () => ["To", "What did they ask?"].map((name) => (find("textbox", name) as HTMLInputElement).value);
  const typed = ["@dana", "They asked for the long checklist"];
  const leaveAndComeBack = async () => {
    await clearElementsOnly();
    await show(<InboxPage tab="replies" go={() => undefined} onChanged={() => undefined} />);
    await clearElementsOnly();
    await show(page);
  };

  it("keep who gets a message and what they asked when the user opens a different tab or page", async () => {
    await show(page);
    await press("button", "Turn on messages");
    await fill(typed[0], typed[1]);
    await leaveAndComeBack();
    expect(fields()).toEqual(typed);
    await press("button", "Draft a message");
    expect(fields()).toEqual(["", ""]);
    await leaveAndComeBack();
    expect(fields()).toEqual(["", ""]);
    messageTo("dana");
  });

  it("show the draft that the AI wrote while the user was on a different page, and write it one time", async () => {
    let write = () => {};
    const isAsked = new Promise<void>((resolve) => (write = resolve));
    const works = api.suggest;
    const suggest = vi.spyOn(api, "suggest").mockImplementation(async (input) => {
      await isAsked;
      return works(input);
    });
    await show(page);
    await press("button", "Turn on messages");
    await fill(typed[0], typed[1]);
    await press("button", "Draft a message");
    await leaveAndComeBack();
    expect(fields()).toEqual(typed);
    expect(find("button", "Writing…").matches(":disabled")).toBe(true);
    write();
    await settle();
    expect(fields()).toEqual(["", ""]);
    messageTo("dana");
    expect(suggest).toHaveBeenCalledTimes(1);
  });

  it("keeps an edited message when the user opens a different page", async () => {
    const text = () => (find("textbox", "Message to @dana") as HTMLTextAreaElement).value;
    await draftMessage();
    await type(find("textbox", "Message to @dana"), "my long edited message");
    await clearElementsOnly();
    await show(page);
    expect(text()).toBe("my long edited message");
    await type(find("textbox", "Message to @dana"), "my long edited message, again");
    await type(find("textbox", "Message to @dana"), "my long edited message");
    await press("button", "Send");
    await press("button", "Send", find("dialog", "Send this message?"));
    expect(document.body.textContent).toMatch(/(Confirmed|Sent) · @dana/);
  });

  it("keeps a message that did not go out and says why", async () => {
    await draftMessage();
    const [draft] = (await api.queue()).drafts;
    const failed = { ...draft, status: "failed", error_message: "@dana does not accept messages." };
    vi.spyOn(api, "send").mockResolvedValue(failed);
    vi.spyOn(api, "queue").mockResolvedValue({ ...(await api.queue()), drafts: [failed] });
    await press("button", "Send");
    await press("button", "Send", find("dialog", "Send this message?"));
    expect(document.body.textContent).toContain("@dana does not accept messages.");
    find("textbox", "Message to @dana");
  });

  it("asks what the person wants, and gives the question to the AI for a draft of its own", async () => {
    const suggest = vi.spyOn(api, "suggest");
    await draftMessage();
    await type(find("textbox", "To"), "@erin");
    expect(find("button", "Draft a message").matches(":disabled")).toBe(true);
    await type(find("textbox", "What did they ask?"), "They asked which database I use");
    await press("button", "Draft a message");
    expect(suggest.mock.calls.map(([input]) => [input.recipient_handle, input.trigger_note, input.text])).toEqual([
      ["@dana", "They asked for the checklist", null],
      ["@erin", "They asked which database I use", null],
    ]);
    expect(messageTo("dana").value).toContain("checklist");
    expect(messageTo("erin").value).toContain("database");
  });

  it("lets the user write alone when the AI fails, and keeps what the user typed", async () => {
    const works = api.suggest;
    api = { ...api, suggest: (input) => (input.text === null ? Promise.reject(new Error("The AI gave no usable message.")) : works(input)) };
    await draftMessage();
    expect(alertText()).toContain("The AI gave no usable message.");
    expect((find("textbox", "What did they ask?") as HTMLInputElement).value).toBe("They asked for the checklist");
    await press("button", "Write it yourself");
    expect(messageTo("dana").value).toBe("");
    expect(find("button", "Send").matches(":disabled")).toBe(true);
  });

  it("writes no draft without an AI, and says how to connect one", async () => {
    connectAi(false);
    await show(page);
    await press("button", "Turn on messages");
    await fill("@dana", "They asked for the checklist");
    await press("button", "Write a message");
    expect(messageTo("dana").value).toBe("");
    find("button", "Connect an AI");
  });

  it("says that messages are private and opens them in the X window", async () => {
    const openOnX = vi.spyOn(api, "openMessagesOnX");
    await draftMessage();
    expect(document.body.textContent).toContain("Messages are private: the app does not read them");
    await press("button", "Open messages on X");
    expect(openOnX).toHaveBeenCalledTimes(1);
  });

  it("keeps the text of a message that is possibly on X, so that Send again can look in the chat", async () => {
    await draftMessage();
    const [draft] = (await api.queue()).drafts;
    const unclear = { ...draft, status: "failed", user_approved_at: "2027-01-01T10:00:00Z", error_message: "X did not show this message yet. Select Send again." };
    const view = await api.queue();
    vi.spyOn(api, "queue").mockResolvedValue({ ...view, drafts: [unclear] });
    const edit = vi.spyOn(api, "edit").mockRejectedValue(new Error("This text is possibly on X already."));
    const send = vi.spyOn(api, "send").mockResolvedValue({ ...unclear, status: "sent" });
    await clearElementsOnly();
    await show(page);
    expect(messageTo("dana").readOnly).toBe(true);
    await press("button", "Send again");
    await press("button", "Send", find("dialog", "Send this message?"));
    expect(send.mock.calls).toEqual([[draft.id, draft.edited_text]]);
    expect(edit).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain("Sent · @dana");
  });

  it("shows who got a message", async () => {
    await draftMessage();
    await press("button", "Send");
    await press("button", "Send", find("dialog", "Send this message?"));
    const sent = [...document.querySelectorAll("details")].find((part) => part.textContent?.includes("Sent (1)"));
    expect(sent?.textContent).toContain("@dana");
  });
});
