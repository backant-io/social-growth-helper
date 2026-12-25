import { beforeEach, describe, expect, it, vi } from "vitest";
import * as autoDmApiModule from "../../lib/autoDmApi";
import { createMockAutoDm, resetMockAutoDm } from "../../lib/autoDmMock";
import { clearScreen, find, press, show, type } from "../../test/screen";
import { InboxPage } from "./InboxPage";

let api: ReturnType<typeof createMockAutoDm>;

beforeEach(async () => {
  await clearScreen();
  resetMockAutoDm();
  api = createMockAutoDm();
  vi.spyOn(autoDmApiModule, "autoDmApi").mockImplementation(() => api);
});

async function draftMessage() {
  await show(<InboxPage tab="messages" go={() => undefined} onChanged={() => undefined} />);
  await press("button", "Turn on messages");
  await type(document.querySelector<HTMLInputElement>('input[placeholder="@handle"]')!, "@dana");
  await press("button", "Draft a message");
}

describe("messages", () => {
  it("are off until the user turns them on, with the rule for whom to write", async () => {
    await show(<InboxPage tab="messages" go={() => undefined} onChanged={() => undefined} />);
    expect(document.body.textContent).toContain("Messages are off");
    expect(document.body.textContent).toContain("Liking or following is not consent.");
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
});
