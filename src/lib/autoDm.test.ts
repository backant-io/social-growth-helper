import { beforeEach, describe, expect, it } from "vitest";
import { AUTO_DM_CONSENT_LINE, DEFAULT_AUTO_DM_SETTINGS, dmStatusLine } from "./autoDm";
import { autoDmApi } from "./autoDmApi";
import { resetMockAutoDm } from "./autoDmMock";

describe("Auto DM defaults", () => {
  it("stays off with a modest daily cap", () => {
    expect(DEFAULT_AUTO_DM_SETTINGS).toEqual({ enabled: false, daily_cap: 5 });
    expect(AUTO_DM_CONSENT_LINE.toLowerCase()).toContain("wrote to you first");
    expect(AUTO_DM_CONSENT_LINE.toLowerCase()).toContain("not permission");
  });

  it("uses calm status copy", () => {
    expect(dmStatusLine({ status: "sending", error_message: null })).toBe("Sending…");
    expect(dmStatusLine({ status: "sent", error_message: null })).toBe("Sent");
    expect(dmStatusLine({ status: "failed", error_message: "X asks for the passcode." })).toBe("X asks for the passcode.");
    expect(dmStatusLine({ status: "failed", error_message: null })).toBe("Didn't send");
    expect(dmStatusLine({ status: "draft", error_message: null })).toBeNull();
  });
});

describe("Auto DM mock ownership", () => {
  beforeEach(() => resetMockAutoDm());

  it("refuses suggest while off and never marks approval on generate", async () => {
    const api = autoDmApi();
    await expect(api.suggest({ recipient_handle: "alice", trigger_kind: "prior_ask", trigger_note: "", text: null })).rejects.toThrow(/Auto DM is off/);
    await api.saveSettings({ ...DEFAULT_AUTO_DM_SETTINGS, enabled: true });
    const d = await api.suggest({ recipient_handle: "@bob", trigger_kind: "prior_ask", trigger_note: "They asked for the list", text: null });
    expect(d.status).toBe("draft");
    expect(d.user_approved_at).toBeNull();
    expect(d.recipient_handle).toBe("bob");
  });

  it("cannot send without an explicit confirm call", async () => {
    const api = autoDmApi();
    await api.saveSettings({ enabled: true, daily_cap: 5 });
    const d = await api.suggest({ recipient_handle: "cara", trigger_kind: "keyword_reply", trigger_note: "YES", text: null });
    const q = await api.queue();
    expect(q.drafts).toHaveLength(1);
    expect(q.drafts[0].user_approved_at).toBeNull();

    await expect(api.send(d.id, "wrong text")).rejects.toThrow(/changed/);
    expect((await api.queue()).drafts[0].status).toBe("draft");

    const sent = await api.send(d.id, d.edited_text);
    expect(sent.status).toBe("sent");
    expect(sent.user_approved_at).toBeTruthy();
    expect((await api.queue()).drafts).toHaveLength(0);
  });
});
