import assert from "node:assert/strict";
import fs from "node:fs";
import { checkKeyboard, readLook } from "./look.mjs";

const NICHE = "local-first software, rust";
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
const button = (scope, name) => scope.getByRole("button", { name, exact: true });
const tab = (page, name) => page.getByRole("tab", { name, exact: true });
const readTheList = (page) => page.waitForTimeout(600);
const heading = (page, name) => page.getByRole("heading", { name, exact: true });

async function finishSetup({ page, save }, isRecorded = false) {
  const keep = (name) => (isRecorded ? save(name) : undefined);
  const dialog = page.getByRole("dialog");
  await button(page, "Take the 1 minute tour").waitFor();
  await keep("welcome");
  await button(page, "Take the 1 minute tour").click();
  await keep("tour");
  while (!(await button(page, "Continue to setup").isVisible())) await button(page, "Next").click();
  await button(page, "Continue to setup").click();

  const confirm = button(dialog, "Confirm and continue");
  assert.ok(await confirm.isDisabled(), "The rules can be confirmed without the check box");
  await keep("rules");
  await dialog.getByRole("checkbox").check();
  await confirm.click();

  await dialog.getByLabel("Niche topics").fill(NICHE);
  await button(dialog, "Save and continue").click();
  await heading(dialog, "Sign in to X").waitFor();
  await button(dialog, "Skip for now").click();
  await heading(dialog, "Connect an AI").waitFor();
  await button(dialog, "Skip for now").click();
  await heading(dialog, "How do you write?").waitFor();
  await button(dialog, "Skip for now").click();
  await heading(dialog, "Almost ready").waitFor();
  await keep("what-is-missing");
  await button(dialog, "Go to Today").click();
  await dialog.waitFor({ state: "hidden" });
  await heading(page, "Today").waitFor();
}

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
  await page.getByRole("status").filter({ hasText: /^Saved$/ }).waitFor();
  await save("preferences-saved");

  const hashtags = await openHashtags(app);
  assert.equal(await hashtags.inputValue(), "none");
  await hashtags.selectOption({ label: "Max 1 hashtag" });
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
  await save("text-too-long");

  await text.fill(POST);
  await button(page, "Emoji").click();
  await page.getByRole("group", { name: "Emoji" }).getByRole("button").first().click();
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
  await button(page, "Use version 1").click();
  assert.match(await text.inputValue(), /^Unpopular opinion/);
  await save("hook-ideas");
  await button(page, "Save").click();
  await page.getByRole("status").filter({ hasText: "Saved in Drafts." }).waitFor();
  assert.equal(await text.inputValue(), "", "The field is not empty after Save");
  await button(page.getByRole("region", { name: "Hook ideas" }), "Close").click();

  await tab(page, "Queue (1)").click();
  await page.getByText("Best times for you").waitFor();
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

  await tab(page, "Drafts (2)").click();
  await save("drafts");
  await page.getByRole("listitem").filter({ hasText: "Thread, 2 parts" }).getByRole("button", { name: "Continue" }).click();
  await page.getByRole("textbox", { name: "Part 2" }).waitFor();
  assert.equal(await page.getByRole("textbox", { name: "Part 2" }).inputValue(), "The second part.");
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
  await readTheList(page);
  await button(waiting.locator("article").first(), "Reply").click();
  await waiting.getByText("Sara Kim").waitFor({ state: "hidden" });
  await page.getByRole("navigation", { name: "Main" }).getByLabel("1 waiting").waitFor();
  await page.locator("summary", { hasText: "Answered (2)" }).click();
  await save("answered");

  await tab(page, "Messages").click();
  await button(page, "Turn on messages").click();
  await page.getByLabel("To", { exact: true }).fill("@dana_demo");
  await page.getByLabel("What did they ask?").fill("They asked for the checklist");
  await button(page, "Draft a message").click();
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
  await new Promise((done) => requestAnimationFrame(done));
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
  await page.keyboard.press("Home");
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
}

const CHART_WINDOWS = [[1000, 700], [1100, 780], [1440, 900]];

function readCards() {
  const cards = [...document.querySelectorAll("main section")].filter((card) => card.querySelector("h3"));
  return cards.flatMap((card) => {
    const name = card.querySelector("h3").textContent;
    const box = card.getBoundingClientRect();
    const outside = [...card.querySelectorAll("button, select")].filter((control) => control.checkVisibility({ opacityProperty: true }) && control.getBoundingClientRect().right > box.right).map((control) => `${name}: ${control.title || control.ariaLabel} is outside the card`);
    const lines = Math.round(card.querySelector("h3").getBoundingClientRect().height / 20);
    const small = [...card.querySelectorAll("svg text")].filter((text) => parseFloat(getComputedStyle(text).fontSize) * text.getScreenCTM().a < 12);
    return [...outside, ...(lines > 2 ? [`${name}: the title has ${lines} lines`] : []), ...(small.length ? [`${name}: the text of the chart is smaller than 12 px`] : [])];
  });
}

async function driveCharts({ page, save }) {
  const problems = [];
  const look = async (label) => {
    await save(label);
    problems.push(...(await readLook(page)).map((problem) => `${label}: ${problem}`), ...(await page.evaluate(readCards)).map((problem) => `${label}: ${problem}`));
  };
  const more = async (name) => {
    await button(page, "More").click();
    await page.getByRole("button", { name }).click();
  };
  const layouts = page.getByLabel("Dashboard layout version").locator("option");
  await button(page, "Customize").click();
  for (const colorScheme of ["light", "dark"]) {
    await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
    for (const [width, height] of CHART_WINDOWS) {
      await page.setViewportSize({ width, height });
      await look(`customize-${colorScheme}-${width}`);
    }
    await button(page, "Done").click();
    await page.setViewportSize({ width: 1000, height: 700 });
    await look(`numbers-${colorScheme}-1000`);
    await button(page, "Customize").click();

    await button(page, "Add widget").focus();
    await page.keyboard.press("Enter");
    const builder = page.getByRole("dialog", { name: "Add a chart" });
    const isInside = () => builder.evaluate((dialog) => dialog.contains(document.activeElement));
    for (let step = 0; step < 12; step++) {
      assert.ok((await isInside()) || (await page.evaluate(() => document.activeElement === document.body)), "The focus goes behind the chart window");
      await page.keyboard.press("Tab");
    }
    await button(builder, "Funnel of impressions by post type").click();
    await builder.getByRole("heading", { name: "Impressions by Post Type" }).waitFor();
    await look(`funnel-${colorScheme}`);
    await button(builder, "Heatmap of reply time and author size").click();
    await builder.getByRole("heading", { name: "Reply Time and Author Size" }).waitFor();
    await look(`second-suggestion-${colorScheme}`);
    await page.keyboard.press("Escape");
    await builder.waitFor({ state: "hidden" });
  }
  assert.deepEqual(problems, [], "Analytics has problems of design");
  await page.emulateMedia({ colorScheme: "light", reducedMotion: "reduce" });

  await more(/^Save new version/);
  await page.waitForFunction(() => document.querySelectorAll("select[aria-label='Dashboard layout version'] option").length === 2);
  await more("Rename layout");
  await page.getByRole("dialog", { name: "Rename layout" }).getByLabel("Name").fill("Week view");
  await page.keyboard.press("Enter");
  await layouts.filter({ hasText: "Week view" }).waitFor({ state: "attached" });
  await more("Delete this layout");
  const question = page.getByRole("dialog", { name: "Delete this layout?" });
  await save("delete-question");
  await button(question, "Cancel").click();
  assert.equal(await layouts.count(), 2, "Cancel deleted the layout");
  assert.ok(await button(page, "More").evaluate((element) => element === document.activeElement), "The focus is lost after the question");
  await more("Delete this layout");
  await button(question, "Delete").click();
  await page.waitForFunction(() => document.querySelectorAll("select[aria-label='Dashboard layout version'] option").length === 1);
  await button(page, "Done").click();
}

async function driveOwnDays({ page, save }) {
  const cardOf = (title) => page.locator("section").filter({ has: page.getByRole("heading", { name: title, exact: true }) });
  const ask = async (title, request) => {
    await button(cardOf(title), "Change").click();
    const dialog = page.getByRole("dialog", { name: `Change: ${title}` });
    await dialog.getByLabel("What do you want to change?").fill(request);
    await button(dialog, "Preview").click();
    return dialog;
  };
  const total = await ask("Impressions", "last 14 days");
  await total.getByText("X gives account totals only for 7 days or 4 weeks").waitFor();
  await save("days-that-x-does-not-give");
  await page.keyboard.press("Escape");

  await button(page, "30 days").click();
  const chart = "Claude vs Grok Performance";
  await button(await ask(chart, "last 7 days"), "Save").click();
  await cardOf(chart).getByText("Always the last 7 days").waitFor();
  await save("own-days");
  await button(await ask(chart, "same days as the page"), "Save").click();
  await cardOf(chart).getByText("Always the last 7 days").waitFor({ state: "hidden" });
}

async function driveAnalytics(app) {
  const { page, dir, save, open, note } = app;
  await finishSetup(app);
  await open("Analytics");
  const summary = page.getByRole("main").getByText(/engagements ·/);
  const month = await summary.textContent();
  await save("30-days");
  await button(page, "7 days").click();
  await page.waitForFunction((before) => !document.body.innerText.includes(before), month);
  await page.getByRole("button", { name: "7 days", pressed: true }).waitFor();
  await save("7-days");
  note(`30 days: ${month}\n7 days: ${await summary.textContent()}`);

  const card = page.locator("section, article, div").filter({ has: page.getByRole("heading", { name: "Claude vs Grok Performance" }) }).filter({ has: button(page, "CSV") }).last();
  const [download] = await Promise.all([page.waitForEvent("download"), button(card, "CSV").click()]);
  const file = `${dir}/export.csv`;
  await download.saveAs(file);
  const [header, ...rows] = fs.readFileSync(file, "utf8").split("\r\n");
  assert.equal(download.suggestedFilename(), "Claude-vs-Grok-Performance-7d.csv");
  assert.ok(header.startsWith("model_family,"), `The first column is wrong: ${header}`);
  const shown = await card.getByRole("listitem").allInnerTexts();
  assert.equal(rows.length, shown.length, "The file and the screen have a different number of rows");
  const nameOnScreen = (family) => (family === "External" ? "Posted outside the app" : family);
  for (const row of rows) assert.ok(shown.some((text) => text.includes(nameOnScreen(row.split(",")[0]))), `The screen does not show ${row}`);
  await page.getByText("Saved as Claude-vs-Grok-Performance-7d.csv").waitFor();
  await driveOwnDays(app);
  await driveCharts(app);

  await tab(page, "What worked").click();
  await page.getByRole("region", { name: "Did better than your usual" }).waitFor();
  await save("what-worked");
}

async function driveDesign(app) {
  const { page, save, open } = app;
  await finishSetup(app);
  await open("Voice");
  await tab(page, "Examples").click();
  await page.getByRole("textbox", { name: "Example text" }).fill(LONG_LINK);
  await button(page, "Add").click();
  await page.getByRole("list", { name: "Your examples" }).getByText(LONG_LINK).waitFor();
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
  await press("Shift+Tab");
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
  while ((await focused()) !== "Post") await press("Tab");
  await page.keyboard.down("Enter");
  await dialog.waitFor();
  await stillAsks("Enter on Post");
  await press("Shift+Tab");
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
  today: { drive: driveToday, rust: [] },
  scout: { drive: driveScout, rust: ["scout::skip_tests::", "scout::repo::", "drafts::", "publish::gate::"] },
  write: { drive: driveWrite, rust: ["creator::drafts::", "creator::queue::", "creator::saves::"] },
  inbox: { drive: driveInbox, rust: ["growth::first_hour::", "auto_dm::"] },
  discover: { drive: driveDiscover, rust: ["formats::", "growth::"] },
  analytics: { drive: driveAnalytics, rust: ["analytics::chart_days_tests::", "analytics::csv::", "analytics::commands::", "analytics::dashboard::", "analytics::sandbox::", "analytics::true_numbers_tests::"] },
  settings: { drive: driveSettings, rust: ["style::", "storage::repo::"], contract: true },
  design: { drive: driveDesign, rust: [] },
  keyboard: { drive: driveKeyboard, rust: [] },
};
