import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import { DEFAULT_AUTO_DM_SETTINGS } from "../../lib/autoDm";
import { autoDmApi } from "../../lib/autoDmApi";
import { resetMockAutoDm } from "../../lib/autoDmMock";
import { GROWTH_VIEWS } from "./CreatorPage";
import { AutoDmQueue } from "./AutoDmQueue";

describe("Auto DM queue UI", () => {
  beforeEach(() => resetMockAutoDm());

  it("sits as the last Place on Creator home", () => {
    expect(GROWTH_VIEWS.map((v) => v.label)).toEqual([
      "First hour",
      "Viral posts",
      "Library",
      "Research",
      "Profiles",
      "DMs",
    ]);
  });

  it("shows calm confirm copy and keeps the Send modal closed until clicked", () => {
    const html = renderToStaticMarkup(<AutoDmQueue locked={false} />);
    expect(html).toContain("Nothing sends until you confirm");
    expect(html).toContain("No Autopilot");
    expect(html).not.toContain("Send this DM?");
    expect(html.toLowerCase()).not.toContain("bulk follow");
  });

  it("only confirms send through the explicit API confirm path", async () => {
    await autoDmApi().saveSettings({ ...DEFAULT_AUTO_DM_SETTINGS, enabled: true });
    const d = await autoDmApi().suggest({ recipient_handle: "dana", trigger_kind: "prior_ask", trigger_note: "DM first" });
    expect(d.user_approved_at).toBeNull();
    const sent = await autoDmApi().send(d.id, d.edited_text);
    expect(sent.status).toBe("confirmed");
    expect(sent.user_approved_at).toBeTruthy();
  });
});
