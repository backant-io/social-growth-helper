import { act } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import * as creatorApiModule from "../../lib/creatorApi";
import { createMockCreator } from "../../lib/creatorMock";
import * as picker from "../../lib/pickComposeMedia";
import type { Place, WriteTab } from "../../lib/place";
import type { OgcDraft } from "../../lib/types";
import { clearElementsOnly, clearScreen, find, focus, key, press, settle, show, type } from "../../test/screen";
import { resetCompose } from "./compose";
import { writeFromPost } from "./help";
import { postWarnings } from "./PostDialog";
import { bestTimesLine } from "./QueuePanel";
import { templateStat } from "./StartFrom";
import { WritePage } from "./WritePage";

let api: ReturnType<typeof createMockCreator>;
const text = () => document.body.textContent ?? "";
const open = (tab: WriteTab = "write") => show(<WritePage tab={tab} go={() => undefined} />);
const field = () => find("textbox", "Post text");
const publishedAt = (draft: OgcDraft): OgcDraft => ({ ...draft, status: "published", published_url: `https://x.com/you/status/${draft.id}` });

beforeEach(async () => {
  await clearScreen();
  resetCompose();
  api = createMockCreator();
  vi.spyOn(creatorApiModule, "creatorApi").mockImplementation(() => api);
});

describe("Write", () => {
  it("opens with an empty text field that has the focus", async () => {
    await open();
    expect(document.activeElement).toBe(field());
    expect((field() as HTMLTextAreaElement).value).toBe("");
    for (const name of ["Post", "Queue", "Save"]) expect(find("button", name).matches(":disabled")).toBe(true);
  });

  it("cannot send a text above the limit, but saves it", async () => {
    await open();
    await type(field(), "x".repeat(281));
    expect(text()).toContain("281/280");
    for (const name of ["Post", "Queue"]) expect(find("button", name).matches(":disabled")).toBe(true);
    await press("button", "Save");
    expect((await api.savesList()).map(({ draft }) => draft.edited_text)).toEqual(["x".repeat(281)]);
  });

  it("makes a thread from a text above the limit, or leads to the limit", async () => {
    const visited: Place[] = [];
    await show(<WritePage tab="write" go={(place) => visited.push(place)} />);
    const sentence = "This sentence says one thing and it has forty more letters than it needs. ";
    await type(field(), sentence.repeat(5));
    await press("button", "Change the limit");
    expect(visited).toEqual([{ section: "settings", tab: "advanced" }]);
    await press("button", "Split into a thread");
    const parts = [...document.querySelectorAll("textarea")].map(({ value }) => value);
    expect(parts).toEqual([sentence.repeat(3).trim(), sentence.repeat(2).trim()]);
    expect(find("button", "Post").matches(":disabled")).toBe(false);
  });

  it("says that a part with only an image needs text, and saves it with its image", async () => {
    const pick = vi.spyOn(picker, "pickComposeMediaFiles").mockResolvedValue(["/tmp/chart.png"]);
    await open();
    await press("button", "Media");
    expect(text()).toContain("The post needs text.");
    expect(find("button", "Post").matches(":disabled")).toBe(true);
    await press("button", "Remove Image · chart.png");
    await type(field(), "First part with words.");
    await press("button", "Add part");
    pick.mockResolvedValue(["/tmp/second.png"]);
    await press("button", "Media");
    expect(text()).toContain("Part 2 needs text.");
    for (const name of ["Post", "Queue"]) expect(find("button", name).matches(":disabled")).toBe(true);
    await press("button", "Save");
    await clearScreen();
    await open("drafts");
    expect(text()).toContain("Thread, 2 parts · With 1 image");
    await press("button", "Continue");
    await clearScreen();
    await open();
    expect(text()).toContain("Image · second.png");
    await type(find("textbox", "Part 2"), "And now with words.");
    expect(find("button", "Post").matches(":disabled")).toBe(false);
  });

  it("adds the same image only one time", async () => {
    vi.spyOn(picker, "pickComposeMediaFiles").mockResolvedValue(["/tmp/dup.png"]);
    await open();
    await press("button", "Media");
    await press("button", "Media");
    expect(document.querySelectorAll('[aria-label="Attached media"] li')).toHaveLength(1);
  });

  it("shows at once why a file cannot go with the post", async () => {
    vi.spyOn(picker, "pickComposeMediaFiles").mockResolvedValue(["/tmp/big.png"]);
    vi.spyOn(api, "checkMedia").mockRejectedValue(new Error("the file is too large"));
    await open();
    await press("button", "Media");
    expect(text()).toContain("the file is too large");
    expect(text()).not.toContain("Image · big.png");
  });

  it("sends the exact text only after the confirmation, then shows the link and an empty field", async () => {
    const publish = vi.spyOn(api, "publish").mockImplementation(async (id, expected) => publishedAt({ ...api.allDrafts().find((d) => d.id === id)!, edited_text: expected }));
    await open();
    await type(field(), "We shipped the pricing page.");
    await key(field(), { key: "Enter", metaKey: true });
    expect(find("dialog", "Post this to X?").textContent).toContain("We shipped the pricing page.");
    expect(publish).not.toHaveBeenCalled();
    await press("button", "Post", find("dialog", "Post this to X?"));
    expect(publish.mock.calls.map(([, expected]) => expected)).toEqual(["We shipped the pricing page."]);
    expect(text()).toContain("Posted.");
    expect(document.querySelector('a[href^="https://x.com/you/status/"]')).not.toBeNull();
    expect((field() as HTMLTextAreaElement).value).toBe("");
  });

  it("keeps the text and says why when X did not take the post", async () => {
    await open();
    await type(field(), "We shipped the pricing page.");
    await press("button", "Post");
    await press("button", "Post", find("dialog", "Post this to X?"));
    expect(text()).toContain("Didn't post: Browser control is only available in the desktop app");
    expect((field() as HTMLTextAreaElement).value).toBe("We shipped the pricing page.");
  });

  it("empties the field when X confirms a post later", async () => {
    let result: OgcDraft["status"] = "unconfirmed";
    const stored = async () => api.allDrafts();
    vi.spyOn(api, "publish").mockImplementation(async (id) => ({ ...(await stored()).find((d) => d.id === id)!, status: "unconfirmed" }));
    vi.spyOn(api, "drafts").mockImplementation(async () => (await stored()).map((d) => ({ ...d, status: result })));
    await open();
    await type(field(), "We shipped the pricing page.");
    await press("button", "Post");
    await press("button", "Post", find("dialog", "Post this to X?"));
    expect(text()).toContain("Not confirmed yet");
    expect(find("button", "Post").matches(":disabled")).toBe(true);
    result = "published";
    await clearElementsOnly();
    await open();
    expect((field() as HTMLTextAreaElement).value).toBe("");
  });

  it("keeps the typed text after a restart of the app", async () => {
    await open();
    await type(field(), "half a thought");
    const kept = localStorage.getItem("write.compose");
    await clearScreen();
    localStorage.setItem("write.compose", kept ?? "");
    resetCompose();
    await open();
    expect((field() as HTMLTextAreaElement).value).toBe("half a thought");
  });
});

describe("a thread", () => {
  async function writeThread() {
    await open();
    await type(field(), "one");
    await press("button", "Add part");
    await type(find("textbox", "Part 2"), "two");
    await press("button", "Add part");
    await type(find("textbox", "Part 3"), "three");
  }

  it("goes out with one confirmation for all parts", async () => {
    const publishThread = vi.spyOn(api, "publishThread").mockImplementation(async (ids) => api.allDrafts().filter((d) => ids.includes(d.id)).map(publishedAt));
    await writeThread();
    expect(document.activeElement).toBe(find("textbox", "Part 3"));
    await press("button", "Post");
    const dialog = find("dialog", "Post these 3 parts to X?");
    for (const part of ["one", "two", "three"]) expect(dialog.textContent).toContain(part);
    await press("button", "Post", dialog);
    expect(publishThread.mock.calls.map(([, texts]) => texts)).toEqual([["one", "two", "three"]]);
    expect(text()).toContain("Posted 3 parts.");
  });

  it("keeps the posted parts, shows the failed one, and continues with the rest", async () => {
    const publishThread = vi.spyOn(api, "publishThread").mockImplementationOnce(async (ids) => {
      const drafts = api.allDrafts();
      const byId = ids.map((id) => drafts.find((d) => d.id === id)!);
      return [publishedAt(byId[0]), { ...byId[1], status: "failed", error_message: "X was slow" }, byId[2]];
    });
    await writeThread();
    await press("button", "Post");
    await press("button", "Post", find("dialog", /Post these 3/));
    expect(document.querySelectorAll("textarea")).toHaveLength(2);
    expect(text()).toContain("Didn't post: X was slow");
    publishThread.mockImplementationOnce(async (ids) => api.allDrafts().filter((d) => ids.includes(d.id)).map(publishedAt));
    await press("button", "Post the rest");
    expect(find("dialog", "Post these 2 parts to X?").textContent).not.toContain("one");
    await press("button", "Post", find("dialog", /Post these 2/));
    expect(publishThread.mock.calls[1][0]).toEqual(publishThread.mock.calls[0][0]);
    expect(text()).toContain("Posted 3 parts.");
  });
});

describe("writing help", () => {
  it("shows versions, uses one, and gives the own text back", async () => {
    await open();
    await type(field(), "pricing pages");
    await press("button", "Hook ideas");
    const versions = find("region", "Hook ideas");
    await press("button", "Use version 1", versions);
    expect((field() as HTMLTextAreaElement).value).toBe("Unpopular opinion: pricing pages is overrated.");
    await press("button", "Use", find("region", "Hook ideas"));
    expect((field() as HTMLTextAreaElement).value).toBe("pricing pages");
  });

  it("changes only the part that the user wanted to improve, and gives the old one back", async () => {
    await open();
    await type(field(), "one");
    await press("button", "Add part");
    await type(find("textbox", "Part 2"), "a weak part");
    await press("button", "Add part");
    await type(find("textbox", "Part 3"), "three");
    const parts = () => [...document.querySelectorAll("textarea")].map(({ value }) => value);
    await focus(find("textbox", "Part 2"));
    await press("button", "Improve my text");
    await press("button", "Use version 1");
    expect(parts()).toEqual(["one", "Clearer: a weak part", "three"]);
    await press("button", "Use version 2");
    expect(parts()).toEqual(["one", "Tighter rewrite of the same point about shipping small things often.", "three"]);
    const own = [...document.querySelectorAll("section li")].filter((row) => row.textContent?.includes("Your text"));
    expect(own.map((row) => row.querySelectorAll("p")[1].textContent)).toEqual(["one\n\na weak part\n\nthree"]);
    await press("button", "Use", own[0]);
    expect(parts()).toEqual(["one", "a weak part", "three"]);
  });

  it("keeps the image when only the words change, and shows it next to the own text", async () => {
    vi.spyOn(picker, "pickComposeMediaFiles").mockResolvedValue(["/tmp/chart.png"]);
    await open();
    await type(field(), "pricing pages");
    await press("button", "Media");
    for (const [help, region] of [["Improve my text", "Better versions"], ["Hook ideas", "Hook ideas"], ["Use Contrarian take with a reason", "Contrarian take with a reason"], ["Plan a thread", "Thread plans"]]) {
      await press("button", help);
      await press("button", "Use version 1");
      expect(document.querySelectorAll('[aria-label="Attached media"] li')).toHaveLength(1);
      expect(find("region", region).textContent).toContain("Your text · With 1 image");
    }
  });

  it("puts a better version into the post that is in the queue, and not next to it", async () => {
    const draft = await api.createBlank(null, "pricing pages");
    await api.queueAdd(draft.id, "2027-01-01T09:00:00Z");
    await open("queue");
    await press("button", "Edit");
    await clearElementsOnly();
    await open();
    await press("button", "Improve my text");
    await press("button", "Use version 1");
    await press("button", "Queue");
    expect((await api.queueList()).map(({ draft: { edited_text }, scheduled_for }) => [edited_text, scheduled_for])).toEqual([["Clearer: pricing pages", "2027-01-01T09:00:00Z"]]);
  });

  it("makes one part from each line of a thread plan", async () => {
    await open();
    await press("button", "Plan a thread");
    await press("button", "Use version 1");
    expect(document.querySelectorAll("textarea")).toHaveLength(4);
    expect((find("textbox", "Part 2") as HTMLTextAreaElement).value).toBe("One concrete example");
  });

  it("starts from a template of the list", async () => {
    await open();
    await press("button", "Use Contrarian take with a reason");
    expect(find("region", "Contrarian take with a reason").querySelectorAll("li")).toHaveLength(3);
  });

  it("shows one clear action when no AI is connected, and keeps the source post", async () => {
    vi.spyOn(api, "variation").mockRejectedValue(new Error("[llm:unset_route] Choose a model for posts first."));
    await open();
    writeFromPost({ handle: "bob", text: "the source" }, async () => "c1");
    await settle();
    expect(find("region", "From @bob").textContent).toContain("the source");
    expect(text()).toContain("Choose a model for posts first.");
    find("button", "Connect an AI");
  });
});

describe("queue and drafts", () => {
  const queueText = async (body: string) => {
    await type(field(), body);
    await press("button", "Queue");
  };

  it("puts a post in the queue and empties the field", async () => {
    await open();
    await queueText("for later");
    expect(text()).toContain("In the queue.");
    expect((field() as HTMLTextAreaElement).value).toBe("");
    find("tab", "Queue (1)");
  });

  it("shows days, sets the next best time, and moves a post back to the drafts", async () => {
    const draft = await api.createBlank(null, "for later");
    await api.queueAdd(draft.id, null);
    await open("queue");
    expect(text()).toContain("Best times for you: 10 am, 6 pm");
    find("region", "No time yet");
    await press("button", /^Best time: /);
    expect((await api.queueList())[0].scheduled_for).not.toBeNull();
    await press("button", "Move to drafts");
    expect(text()).toContain("The queue is empty");
    find("tab", "Drafts (1)");
    expect((await api.savesList()).map((save) => save.draft.edited_text)).toEqual(["for later"]);
  });

  it("keeps the parts of a saved thread together", async () => {
    await open();
    await type(field(), "one");
    await press("button", "Add part");
    await type(find("textbox", "Part 2"), "two");
    await press("button", "Save");
    find("tab", "Drafts (1)");
    await clearScreen();
    await open("drafts");
    expect(text()).toContain("Thread, 2 parts");
    await press("button", "Continue");
    await clearScreen();
    await open();
    expect([...document.querySelectorAll("textarea")].map((area) => area.value)).toEqual(["one", "two"]);
  });

  it("asks about the same text that is not confirmed in an other place, and does not offer Post", async () => {
    const draft = await api.createBlank(null, "my own post");
    await api.queueAdd(draft.id, null);
    const [item] = await api.queueList();
    vi.spyOn(api, "queueList").mockResolvedValue([{ ...item, draft: { ...item.draft, unknown_result: { draft_id: "d9", what: "your reply to @bob", look_url: "https://x.com/me", text_known: true, can_deny: true } } }]);
    await open("queue");
    for (const part of ["The same text in your reply to @bob is not confirmed yet.", "Look on X", "It is on X"]) expect(text()).toContain(part);
    expect(text()).not.toContain("post again");
    expect(find("button", "Post").matches(":disabled")).toBe(true);
  });

  it("gives an empty queue and an empty draft list one next step", async () => {
    await open("queue");
    find("button", "Write a post");
    await clearScreen();
    await open("drafts");
    find("button", "Write a post");
  });
});

it("asks before it discards a template that the user changed", async () => {
  await open();
  await press("button", "New template");
  const dialog = () => find("dialog", "New template");
  const cancel = async () => {
    await act(async () => void dialog().dispatchEvent(new Event("cancel", { cancelable: true })));
  };
  await type(find("textbox", "Name", dialog()), "One hour of work");
  await cancel();
  await press("button", "Keep writing", dialog());
  expect((find("textbox", "Name", dialog()) as HTMLInputElement).value).toBe("One hour of work");
  await press("button", "Cancel", dialog());
  await press("button", "Discard", dialog());
  expect(document.querySelector("dialog")).toBeNull();
  await press("button", "New template");
  await cancel();
  expect(document.querySelector("dialog")).toBeNull();
});

describe("Escape", () => {
  it("closes the emoji and goes back to the text", async () => {
    await open();
    await press("button", "Emoji");
    find("button", "Insert 🚀");
    await key(document.activeElement ?? document.body, { key: "Escape" });
    expect(() => find("button", "Insert 🚀")).toThrow("No button");
    expect(document.activeElement).toBe(field());
  });

  it("closes the menu of a template, and a click outside or a choice does also", async () => {
    await open();
    const menu = document.querySelector("details");
    if (!menu) throw new Error("no menu");
    const isOpenAfter = async (work: () => Promise<void>) => {
      menu.open = true;
      await work();
      return menu.open;
    };
    expect(await isOpenAfter(() => key(document.body, { key: "Escape" }))).toBe(false);
    expect(await isOpenAfter(async () => void document.body.dispatchEvent(new Event("pointerdown", { bubbles: true })))).toBe(false);
    expect(await isOpenAfter(async () => void menu.querySelector("button")?.dispatchEvent(new Event("pointerdown", { bubbles: true })))).toBe(true);
    expect(await isOpenAfter(() => press("button", "Edit", menu))).toBe(false);
    find("dialog", "Edit template");
  });
});

describe("words", () => {
  const draft = (over: Partial<OgcDraft>): OgcDraft => ({ id: "d1", viral_format_id: null, batch_id: null, topic_seed: "", initial_text: "", edited_text: "", edit_distance: 0, media_paths: [], model_used: "m", status: "draft", similarity: null, published_url: null, error_message: null, user_approved_at: null, published_at: null, created_at: "", ...over });

  it("warns before a post that copies, is not finished, or begs", () => {
    expect(postWarnings(draft({ edited_text: "We shipped it this week." }), 0.5)).toEqual([]);
    expect(postWarnings(draft({ similarity: 0.61, edited_text: "{point}" }), 0.5)).toEqual(["61% of the words are the same as in the source post.", "It still has {placeholders} to fill in."]);
    expect(postWarnings(draft({ edited_text: "Reply YES and I'll send it" }), 0.5)[0]).toContain("engagement ask");
  });

  it("says how good a template is without a false number", () => {
    expect(templateStat({ personal_win_rate: 0.42, observed_win_rate: 0.9 })).toBe("Worked for you 42% of the time");
    expect(templateStat({ personal_win_rate: null, observed_win_rate: 0.38 })).toBe("Worked for others 38% of the time");
    expect(templateStat({ personal_win_rate: null, observed_win_rate: null })).toBe("New");
  });

  it("does not invent best times without data", () => {
    expect(bestTimesLine({ status: "insufficient", hours: [], sample_count: 2, span_days: 3, message: "Need about 2 weeks of replies." })).toBe("Need about 2 weeks of replies.");
  });
});
