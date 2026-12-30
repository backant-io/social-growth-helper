import assert from "node:assert/strict";
import { driveAnalytics } from "./analytics.mjs";
import { checkKeyboard, readLook } from "./look.mjs";
import { button, finishSetup, heading, NICHE, readTheList, TAB, tab } from "./page.mjs";

const LONG_LINK = `https://example.com/${"abcdefghij".repeat(15)}`;
const POST = "Local-first apps start fast because no server is in the way.";
const PAGES = {
  Today: [],
  Scout: [],
  Write: ["Queue", "Drafts"],
  Inbox: ["Messages"],
  Discover: ["Library", "Profiles", "Research"],
  Analytics: ["What worked"],
  Voice: ["Replies", "Examples", "Suggestions (3)"],
  Settings: ["AI models", "Activity", "Advanced"],
};

async function driveOnboarding(app) {
  const { page, save, open } = app;
  await page.locator("nav").getByText("locked").first().waitFor();
  await finishSetup(app, true);
  await page.getByRole("listitem").filter({ hasText: "Sign in to X" }).waitFor();
  await page.getByRole("listitem").filter({ hasText: "Connect an AI" }).waitFor();
  await save("today-shows-the-next-step");
  await page.reload();
  await button(page, "Change goals").waitFor();
  assert.equal(await page.getByRole("dialog").count(), 0, "The setup opens again after a restart");
  await open("Settings");
  assert.equal(await page.getByLabel("Niche topics").inputValue(), NICHE);
  await save("topics-after-restart");
}

async function driveSkip(app) {
  const { page, save, open } = app;
  await button(page, "Skip setup and explore").click();
  await open("Scout");
  await page.getByText("The setup is not finished.").waitFor();
  await save("scout-shows-the-open-setup");
  await button(page, "Finish setup").click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("checkbox").check();
  await button(dialog, "Confirm and continue").click();
  await button(dialog, "Skip setup").click();
  await dialog.waitFor({ state: "hidden" });
  await heading(page, "Today").waitFor();
  assert.equal(await page.getByText("The setup is not finished.").count(), 0, "The setup is open after the rules are confirmed");

  await open("Settings");
  await button(page, "Replay tour").click();
  await page.keyboard.press("ArrowRight");
  await page.getByText("2 of 8").waitFor();
  await button(dialog, "Back").focus();
  await page.keyboard.press("Enter");
  await page.getByText("1 of 8").waitFor();
  while (!(await button(dialog, "Done").isVisible())) await button(dialog, "Next").click();
  await save("last-card-of-the-replayed-tour");
  await button(dialog, "Done").click();
  await dialog.waitFor({ state: "hidden" });
  await heading(page, "Settings").waitFor();
}

async function driveToday(app) {
  const { page, save, open } = app;
  await finishSetup(app);
  const progress = page.getByRole("region", { name: "Progress" });
  await progress.getByText("of 10").waitFor();
  const actions = page.getByRole("region", { name: "Next" }).getByRole("listitem");
  const count = await actions.count();
  assert.ok(count > 0 && count <= 5, `Today shows ${count} actions`);
  for (const action of await actions.all()) assert.equal(await action.getByRole("button").count(), 1, "An action has more than one button");
  await save("progress-and-next-actions");

  await button(page, "Change goals").click();
  const goals = page.getByRole("dialog", { name: "Your goals for one day" });
  await goals.getByLabel("Replies").fill("4");
  await save("goals");
  await button(goals, "Save").click();
  await progress.getByText("of 4").waitFor();
  assert.equal(await actions.filter({ hasText: "to your goal" }).count(), 0, "Today asks for replies after the goal is reached");

  await actions.filter({ hasText: "wait for your answer" }).getByRole("button").click();
  await heading(page, "Inbox").waitFor();
  await open("Today");
  await save("goal-reached");
}

async function openHashtags({ page, open }) {
  await open("Voice");
  return page.getByLabel("Hashtags");
}

async function driveSettings(app) {
  const { page, save, open } = app;
  await finishSetup(app);
  await open("Settings");
  await page.getByLabel("Accounts to avoid").fill("@spam_account");
  await button(page, "Save preferences").click();
  await page.getByRole("status").filter({ hasText: /^Saved\.$/ }).waitFor();
  await save("preferences-saved");

  const hashtags = await openHashtags(app);
  assert.equal(await hashtags.inputValue(), "none");
  await hashtags.selectOption({ label: "Max 1 hashtag" });
  await tab(page, "Examples").click();
  await tab(page, "Your voice").click();
  assert.equal(await hashtags.inputValue(), "max_1", "A change in Voice is lost after a change of the tab");
  await save("max-1-hashtag-selected");
  await button(page, "Save").click();
  await page.getByText("Saved as version 1.").waitFor();
  await page.locator("summary", { hasText: "Versions" }).click();
  const version = page.getByRole("listitem").filter({ hasText: "Version 1 In use" }).or(page.getByRole("listitem").filter({ hasText: /Version 1\s*In use/ })).first();
  await button(version, "Show changes").click();
  await page.getByText(/hashtag.*max_1/i).scrollIntoViewIfNeeded();
  await save("version-saved");

  await page.reload();
  assert.equal(await (await openHashtags(app)).inputValue(), "max_1", "The hashtag rule is lost after a restart");
  await save("max-1-hashtag-after-restart");
  await open("Settings");
  assert.equal(await page.getByLabel("Accounts to avoid").inputValue(), "spam_account");
  await tab(page, "Activity").click();
  await page.getByText("Scout finished").waitFor();
  await save("activity");

  await tab(page, "Advanced").click();
  await page.locator("summary", { hasText: "Viral posts, writing and messages" }).click();
  await page.getByLabel("Messages per day").fill("50");
  await button(page, "Save messages").click();
  const refused = page.getByRole("alert").filter({ hasText: "Not saved" });
  await refused.waitFor();
  const [line, saveButton] = await Promise.all([refused.boundingBox(), button(page, "Save messages").boundingBox()]);
  assert.ok(Math.abs(line.y - saveButton.y) < 60, "The reason is not near the button");
  await save("refused-limit");

  const profiles = page.getByRole("region", { name: "Profiles" });
  await profiles.getByLabel("Follows per day").fill("12");
  await button(page, "Save growth limits").click();
  await profiles.getByRole("status").filter({ hasText: "Saved." }).waitFor();
  await page.getByLabel("New replies in the first hour after your post").check();
  await tab(page, "General").click();
  await tab(page, "Advanced").click();
  await page.locator("summary", { hasText: "Viral posts, writing and messages" }).click();
  assert.equal(await profiles.getByLabel("Follows per day").inputValue(), "12", "A notification changed the limits for profiles");
  assert.equal(await page.getByLabel("Messages per day").inputValue(), "50", "A typed limit is lost after a change of the tab");
  await save("limits-after-a-notification");

  const data = page.getByRole("region", { name: "Your data" });
  await button(data, "Export").click();
  await data.getByText(/^Saved .+ to .+\.zip$/).waitFor();
  await button(data, "Choose a file").click();
  const question = page.getByRole("dialog", { name: "Replace your data?" });
  await question.waitFor();
  await save("import-question");
  await button(question, "Keep my data").click();
  await question.waitFor({ state: "detached" });
  assert.equal(await data.getByText(/Imported/).count(), 0, "The data is replaced after Keep my data");
  await button(data, "Choose a file").click();
  await button(question, "Replace my data").click();
  await data.getByText("Your data from before is in").scrollIntoViewIfNeeded();
  await save("data-imported");
  await page.locator("summary", { hasText: "Viral posts, writing and messages" }).click();
  assert.notEqual(await page.getByLabel("Messages per day").inputValue(), "50", "A typed limit is still there after an import");
}

async function driveWrite(app) {
  const { page, save, open } = app;
  await finishSetup(app);
  await open("Write");
  const text = page.getByRole("textbox", { name: "Post text" });
  assert.ok(await text.evaluate((area) => area === document.activeElement), "The text field is not ready to type");
  assert.ok(await button(page, "Queue").isDisabled(), "An empty text can go to the queue");
  await save("empty-field");
  await page.keyboard.type("x".repeat(281));
  await page.getByText("281/280").waitFor();
  assert.ok(await button(page, "Post").isDisabled(), "A text above the limit can be posted");
  assert.ok(await button(page, "Save").isEnabled(), "A text above the limit cannot be saved");
  await text.fill("One sentence of a long text that needs more than one post. ".repeat(8));
  await save("text-too-long");
  await button(page, "Split into a thread").click();
  await page.getByRole("textbox", { name: "Part 2" }).waitFor();
  assert.equal(await page.getByLabel("Wait between the parts").inputValue(), "60");
  await save("split-into-a-thread");
  await button(page, "Clear").click();
  await button(page, "Undo").click();
  await page.getByRole("textbox", { name: "Part 2" }).waitFor();
  await button(page, "Clear").click();

  await text.fill(POST);
  const emoji = page.getByRole("group", { name: "Emoji" });
  await button(page, "Emoji").click();
  await page.keyboard.press("Escape");
  await emoji.waitFor({ state: "detached" });
  await button(page, "Emoji").click();
  await emoji.getByRole("button").first().click();
  await page.keyboard.press("Escape");
  const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(page, "Media").click()]);
  await chooser.setFiles({ name: "chart.png", mimeType: "image/png", buffer: Buffer.from("png") });
  await page.getByText("Image · chart.png").waitFor();
  await button(page, "Add part").click();
  await page.keyboard.type("The second part.");
  await save("thread-with-media");
  await button(page, "Post").click();
  const thread = page.getByRole("dialog", { name: "Post these 2 parts to X?" });
  await thread.getByText("With 1 image").waitFor();
  await save("confirmation-of-a-thread");
  await button(thread, "Back").click();
  await button(page, "Queue").click();
  await page.getByText("In the queue.").waitFor();
  assert.equal(await text.inputValue(), "", "The field is not empty after Queue");

  await button(page, "Hook ideas").click();
  await page.getByRole("textbox", { name: "What should change?" }).fill("Shorter, about my last launch");
  await button(page, "3 more").click();
  await button(page, "Use version 1").click();
  assert.match(await text.inputValue(), /^Unpopular opinion: .*Shorter, about my last launch/);
  await save("hook-ideas");
  await button(page, "Save").click();
  await page.getByRole("status").filter({ hasText: "Saved in Drafts." }).waitFor();
  assert.equal(await text.inputValue(), "", "The field is not empty after Save");
  await button(page.getByRole("region", { name: "Hook ideas" }), "Remove all").click();

  const menu = page.getByLabel("More for Contrarian take with a reason");
  const archive = button(page, "Archive");
  await menu.click();
  await archive.waitFor();
  await page.keyboard.press("Escape");
  await archive.waitFor({ state: "hidden" });
  await menu.click();
  await heading(page, "Write").click();
  await archive.waitFor({ state: "hidden" });

  await tab(page, "Queue (1)").click();
  await page.getByText("Best times for you").waitFor();
  const time = page.getByLabel("Day and time");
  const opensWithOneClick = async () => {
    await button(page, "Post").click();
    await thread.getByText(POST).waitFor();
    await button(thread, "Back").click();
  };
  await button(page, "Set a time").click();
  await time.waitFor();
  await opensWithOneClick();
  await page.getByRole("region", { name: "No time yet" }).waitFor();
  await button(page, "Set a time").click();
  await time.fill("2099-02-03T09:30");
  await page.keyboard.press("Enter");
  await page.getByRole("region", { name: "Tuesday, Feb 3" }).waitFor();
  await time.fill("2099-02-04T09:30");
  await opensWithOneClick();
  await page.getByRole("region", { name: "Wednesday, Feb 4" }).waitFor();
  await time.fill("");
  await page.keyboard.press("Enter");
  await page.getByText("Thread, 2 parts").waitFor();
  await page.getByRole("button", { name: /^Best time: / }).click();
  await page.getByRole("region", { name: /Today|Tomorrow/ }).waitFor();
  await save("queue-with-a-time");
  await button(page, "Post").click();
  await thread.getByText(POST).waitFor();
  await button(thread, "Back").click();
  await button(page, "Edit").click();
  await page.getByRole("textbox", { name: "Part 2" }).waitFor();
  await button(page, "Clear").click();
  await page.getByRole("textbox", { name: "Part 2" }).waitFor({ state: "detached" });
  await tab(page, "Queue (1)").click();
  await button(page, "Move to drafts").click();
  await page.getByText("The queue is empty").waitFor();
  await page.getByText("Best times for you").waitFor();

  await tab(page, "Drafts (2)").click();
  await save("drafts");
  await page.getByRole("listitem").filter({ hasText: "Shorter, about" }).getByRole("button", { name: "Delete" }).click();
  await button(page.getByRole("dialog", { name: "Delete this draft?" }), "Delete").click();
  await tab(page, "Drafts (1)").waitFor();
  await page.getByRole("listitem").filter({ hasText: "Thread, 2 parts" }).getByRole("button", { name: "Continue" }).click();
  await page.getByRole("textbox", { name: "Part 2" }).waitFor();
  assert.equal(await page.getByRole("textbox", { name: "Part 2" }).inputValue(), "The second part.");

  await page.setViewportSize({ width: 1000, height: 700 });
  for (let part = 3; part <= 9; part++) {
    await button(page, "Add part").click();
    await page.keyboard.type(`Part ${part}. ${"Some words that fill the line. ".repeat(8)}`);
  }
  await button(page, "Post").click();
  const long = page.getByRole("dialog", { name: "Post these 9 parts to X?" });
  for (const shown of [heading(long, "Post these 9 parts to X?"), long.getByText(POST), button(long, "Post"), button(long, "Back")]) {
    const { y, height } = await shown.boundingBox();
    assert.ok(y >= 0 && y + height <= 700, "The dialog of a long thread does not open at its start");
  }
  await save("confirmation-of-a-long-thread");
  await button(long, "Back").click();

  await button(page, "Remove part 9").click();
  await button(page, "Clear").click();
  await text.fill("My own long story.");
  await button(page, "Improve my text").click();
  await button(page, "Use version 2").click();
  await page.reload();
  await open("Write");
  await page.getByRole("region", { name: "Your earlier text" }).getByText("My own long story.").waitFor();
  await button(page, "Clear").click();
  for (let step = 0; step < 3; step++) await button(page, "Undo").click();
  await page.getByRole("textbox", { name: "Part 9" }).waitFor();
  await save("after-a-restart");
}

async function driveInbox(app) {
  const { page, save, open } = app;
  await finishSetup(app);
  await open("Inbox");
  const waiting = page.getByRole("list", { name: "Waiting" });
  await waiting.getByText("Sara Kim").waitFor();
  const reply = waiting.getByRole("textbox", { name: "Your reply" }).first();
  await page.waitForFunction(() => document.querySelector("main textarea")?.value !== "");
  assert.notEqual(await reply.inputValue(), "", "The reply has no draft");
  await save("replies-with-drafts");
  await reply.fill("My own long answer.");
  await readTheList(page);
  await button(waiting.locator("article").first(), "Skip this post").click();
  await page.getByRole("status").filter({ hasText: "Skipped Sara Kim." }).waitFor();
  assert.equal(await page.getByRole("dialog").count(), 0, "Skip asks although Undo is there");
  await save("skipped-with-undo");
  await readTheList(page);
  await button(page, "Undo").click();
  await waiting.getByRole("textbox", { name: "Your reply" }).nth(1).waitFor();
  await page.waitForFunction(() => document.querySelector("main textarea")?.value === "My own long answer.");
  await readTheList(page);
  await button(waiting.locator("article").first(), "Reply").click();
  await waiting.getByText("Sara Kim").waitFor({ state: "hidden" });
  await page.getByRole("navigation", { name: "Main" }).getByLabel("1 waiting").waitFor();
  await page.locator("summary", { hasText: "Answered (2)" }).click();
  await save("answered");

  await tab(page, "Messages").click();
  await button(page, "Turn on messages").click();
  await page.getByText("Messages are private").waitFor();
  await button(page, "Open messages on X").waitFor();
  await page.getByLabel("To", { exact: true }).fill("@dana_demo");
  assert.ok(await button(page, "Write a message").isDisabled(), "A message without a question can be written");
  await page.getByLabel("What did they ask?").fill("They asked for the checklist");
  await tab(page, "Replies").click();
  await open("Write");
  await open("Inbox");
  await tab(page, "Messages").click();
  assert.equal(await page.getByLabel("To", { exact: true }).inputValue(), "@dana_demo", "The handle is lost after a change of the page");
  assert.equal(await page.getByLabel("What did they ask?").inputValue(), "They asked for the checklist", "The question is lost after a change of the page");
  await button(page, "Write a message").click();
  await page.getByRole("textbox", { name: "Message to @dana_demo" }).fill("Here is the checklist.");
  await button(page, "Send").click();
  const dialog = page.getByRole("dialog", { name: "Send this message?" });
  await dialog.getByText("Here is the checklist.").waitFor();
  await save("message-confirmation");
  await button(dialog, "Back").click();
}

async function clickAfterABarMovedThePage(element) {
  const before = element.getBoundingClientRect().top;
  Object.defineProperty(navigator, "onLine", { value: false, configurable: true });
  window.dispatchEvent(new Event("offline"));
  for (let frame = 0; frame < 120 && element.getBoundingClientRect().top === before; frame++) await new Promise((done) => requestAnimationFrame(done));
  const { x, y, width, height } = element.getBoundingClientRect();
  element.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1, clientX: x + width / 2, clientY: y + height / 2 }));
  return y - before;
}

async function driveScout(app) {
  const { page, save, open } = app;
  await finishSetup(app);
  await page.getByRole("listitem").filter({ hasText: "from Scout" }).getByRole("button", { name: "Reply" }).dblclick();
  const cards = page.getByRole("main").getByRole("article");
  const card = cards.filter({ hasText: "Naval" });
  const reply = card.getByRole("textbox", { name: "Your reply" });
  const like = card.getByRole("switch", { name: "Like the post too" });
  await page.waitForFunction(() => document.querySelector("main textarea")?.value !== "");
  assert.ok(await like.isChecked(), "The like is off at the first start");
  await readTheList(page);
  assert.equal(await cards.count(), 2, "A double click on Today sent a reply that the user did not read");
  await save("replies-with-the-like-switch");

  await reply.click();
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.type("I my own words.");
  await page.keyboard.press("Meta+ArrowLeft");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.type(" typed");
  await page.keyboard.press("ControlOrMeta+1");
  await heading(page, "Today").waitFor();
  await page.keyboard.press("ControlOrMeta+2");
  await heading(page, "Scout").waitFor();
  assert.equal(await reply.inputValue(), "I typed my own words.", "The typed text is lost after a change of the page");
  await readTheList(page);
  await button(card, "Skip this post").click();
  const question = page.getByRole("dialog", { name: "Skip this post?" });
  await save("question-before-own-text-is-deleted");
  await readTheList(page);
  await button(question, "Back").click();

  await button(card, "Repost options").click();
  await page.getByRole("menuitem", { name: "Repost" }).click();
  await button(card, "Reposted. Repost options").waitFor();
  await like.click();
  await open("Today");
  await open("Scout");
  await readTheList(page);
  await button(card, "Reposted. Repost options").click();
  await page.getByRole("menuitem", { name: "Undo repost" }).waitFor();
  await page.keyboard.press("Escape");
  assert.equal(await like.isChecked(), false, "The last choice for the like is lost");
  await save("after-a-change-of-the-page");

  assert.equal(await cards.count(), 2);
  const moved = await button(card, "Reply").evaluate(clickAfterABarMovedThePage);
  assert.ok(moved > 0, "The bar did not move the posts");
  await save("nothing-goes-out-after-a-bar-moved-the-posts");
  assert.equal(await cards.count(), 2, "A click sent the reply that a bar moved under the pointer");
  await page.evaluate(() => {
    delete navigator.onLine;
    window.dispatchEvent(new Event("online"));
  });
  await readTheList(page);
  await button(card, "Reply").dblclick();
  await card.waitFor({ state: "hidden" });
  await save("one-reply-after-a-double-click");
  assert.equal(await cards.count(), 1, "A double click sent the next reply also");
}

async function driveDiscover(app) {
  const { page, save, open } = app;
  await finishSetup(app);
  const startsIn = async (label) => {
    await heading(page, "Write").waitFor();
    const versions = page.getByRole("region", { name: label });
    await button(versions, "Use version 1").click();
    assert.notEqual(await page.getByRole("textbox", { name: "Post text" }).inputValue(), "", `${label} gives no draft`);
  };
  await open("Discover");
  await page.getByRole("button", { name: "Write from this" }).first().waitFor();
  await save("viral-posts");
  await page.getByRole("button", { name: "Write from this" }).first().click();
  await startsIn("From @alice");
  await save("draft-from-a-viral-post");

  await open("Discover");
  await tab(page, "Library").click();
  await page.getByRole("textbox", { name: "Keyword or @handle" }).fill("local-first");
  await button(page, "Search").click();
  await page.getByRole("region", { name: "Results for local-first" }).getByRole("button", { name: "Save" }).first().click();
  await page.getByRole("region", { name: "Picked for you" }).waitFor();
  await save("library");
  await page.getByRole("button", { name: "Write from this" }).first().click();
  await startsIn("From @alicepark");

  await open("Discover");
  await tab(page, "Profiles").click();
  await save("profiles");
  await page.getByRole("button", { name: "See what works" }).first().click();
  await button(page, "Read this profile").click();
  await button(page, "Write from this").click();
  await startsIn("From @alicepark");

  await open("Discover");
  await tab(page, "Research").click();
  await button(page, "Run research").click();
  await page.getByText("Number-led lesson").waitFor();
  await save("research");
  await page.getByRole("region", { name: "Formats that work now" }).getByRole("button", { name: "Write from this" }).first().click();
  await startsIn("Number-led lesson");
}

async function driveDesign(app) {
  const { page, save, open } = app;
  await finishSetup(app);
  await open("Voice");
  await tab(page, "Examples").click();
  await page.getByRole("textbox", { name: "Example text" }).fill(LONG_LINK);
  await button(page, "Add").click();
  await page.getByRole("list", { name: "Your examples" }).getByText(LONG_LINK).waitFor();
  await tab(page, "Your voice").click();
  await page.getByRole("textbox", { name: "Never write" }).fill(LONG_LINK);
  await page.setViewportSize({ width: 1000, height: 700 });
  await button(page, "Save").click();
  const saved = await page.getByText("Saved as version 1.").boundingBox();
  assert.ok(saved.y + saved.height <= 700, "The result of Save is below the window");
  await page.getByRole("list", { name: "Never write: words" }).getByText(LONG_LINK).waitFor();
  const problems = [];
  for (const colorScheme of ["light", "dark"]) {
    await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
    for (const [keys, name] of [["ControlOrMeta+k", "Go to"], ["?", "Keyboard shortcuts"]]) {
      await heading(page, await page.locator("main h1").textContent()).click();
      await page.keyboard.press(keys);
      await page.getByRole("dialog", { name }).waitFor();
      await save(`${name.replaceAll(" ", "-")}-${colorScheme}`);
      problems.push(...(await readLook(page)).map((problem) => `${name}-${colorScheme}: ${problem}`));
      await page.keyboard.press("Escape");
    }
    for (const [width, height] of [[1000, 700], [1440, 900]]) {
      await page.setViewportSize({ width, height });
      for (const [section, tabs] of Object.entries(PAGES)) {
        await open(section);
        await heading(page, section).waitFor();
        for (const name of [null, ...tabs]) {
          if (name) await tab(page, name).click();
          await page.locator(".animate-pulse").first().waitFor({ state: "detached" });
          const label = [section, name, colorScheme, width].filter(Boolean).join("-");
          await save(label.replaceAll(/[^\w-]+/g, "-"));
          problems.push(...(await readLook(page)).map((problem) => `${label}: ${problem}`));
        }
      }
    }
  }
  assert.deepEqual(problems, [], "The pages have problems of design");
  await page.setViewportSize({ width: 1000, height: 700 });
  for (const section of Object.keys(PAGES)) {
    await open(section);
    await heading(page, section).waitFor();
    await checkKeyboard(page, section);
  }
  await page.addStyleTag({ content: "*, *:focus, *:focus-visible, *:focus-within { outline: none !important; box-shadow: none !important; border-color: gray !important; }" });
  await assert.rejects(checkKeyboard(page, "A page without focus marks"), /No focus mark/);
}

async function driveKeyboard(app) {
  const { page, save } = app;
  await finishSetup(app);
  const press = (keys) => page.keyboard.press(keys);
  const focused = () => page.evaluate(() => document.activeElement?.getAttribute("aria-label") ?? document.activeElement?.textContent?.trim());
  const stillAsks = async (keys) => {
    for (let repeat = 0; repeat < 3; repeat++) await page.keyboard.down("Enter");
    await page.keyboard.up("Enter");
    assert.ok(await dialog.isVisible(), `A held ${keys} confirms the post`);
    assert.equal(await page.getByText("Didn't post").count(), 0, `A held ${keys} sends the post`);
    await press("Escape");
    await dialog.waitFor({ state: "hidden" });
  };
  await press("ControlOrMeta+3");
  await heading(page, "Write").waitFor();
  assert.equal(await focused(), "Post text");
  await page.keyboard.type(POST);
  await press("ControlOrMeta+Enter");
  const dialog = page.getByRole("dialog", { name: "Post this to X?" });
  await dialog.waitFor();
  assert.equal(await focused(), "Post", "The confirmation has no focus");
  await press(`Shift+${TAB}`);
  assert.equal(await focused(), "Back", "The focus leaves the dialog");
  await save("dialog-with-the-keyboard");
  await press("Escape");
  await dialog.waitFor({ state: "hidden" });
  assert.equal(await focused(), "Post text", "The focus is lost after the dialog");
  await page.keyboard.down("ControlOrMeta");
  await page.keyboard.down("Enter");
  await dialog.waitFor();
  await page.keyboard.up("ControlOrMeta");
  await stillAsks("Cmd+Enter");
  while ((await focused()) !== "Post") await press(TAB);
  await page.keyboard.down("Enter");
  await dialog.waitFor();
  await stillAsks("Enter on Post");
  await press(`Shift+${TAB}`);
  assert.equal(await focused(), "Queue");
  await press("Enter");
  await page.getByText("In the queue.").waitFor();

  await press("ControlOrMeta+k");
  await page.keyboard.type("open the queue");
  await press("Enter");
  await page.getByText(POST).waitFor();
  assert.equal(await tab(page, "Queue (1)").getAttribute("aria-selected"), "true");
  await tab(page, "Queue (1)").focus();
  await press("ArrowRight");
  await page.getByText("No drafts").waitFor();

  await press("ControlOrMeta+5");
  await heading(page, "Discover").waitFor();
  await press(TAB);
  assert.ok(await page.evaluate(() => document.querySelector("main").contains(document.activeElement) && document.activeElement.tagName === "BUTTON"), "The first Tab after a shortcut is not in the new page");

  await press("ControlOrMeta+2");
  await heading(page, "Scout").waitFor();
  await page.locator("#scout-card-1").waitFor();
  await press("j");
  await press("Enter");
  assert.equal(await page.evaluate(() => document.activeElement?.closest("li")?.id), "scout-card-1", "Enter does not open the reply");
  await save("reply-with-the-keyboard");
  await press("ControlOrMeta+Enter");
  await page.locator("#scout-card-1").waitFor({ state: "hidden" });
}

export const FEATURES = {
  onboarding: { drive: driveOnboarding, rust: ["onboarding::", "storage::repo::"] },
  skip: { drive: driveSkip, rust: [] },
  today: { drive: driveToday, rust: ["today::", "growth::follow_up::"] },
  scout: { drive: driveScout, rust: ["scout::skip_tests::", "scout::repo::", "drafts::", "publish::gate::"] },
  write: { drive: driveWrite, rust: ["creator::drafts::", "creator::queue::", "creator::saves::"] },
  inbox: { drive: driveInbox, rust: ["inbox::", "growth::first_hour::", "auto_dm::"] },
  discover: { drive: driveDiscover, rust: ["formats::", "growth::", "research::"] },
  analytics: { drive: driveAnalytics, rust: ["analytics::chart_days_tests::", "analytics::csv::", "analytics::commands::", "analytics::dashboard::", "analytics::sandbox::", "analytics::true_numbers_tests::"] },
  settings: { drive: driveSettings, rust: ["style::", "storage::repo::"], contract: true },
  design: { drive: driveDesign, rust: [] },
  keyboard: { drive: driveKeyboard, rust: [] },
};
