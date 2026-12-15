import assert from "node:assert/strict";
import fs from "node:fs";

const NICHE = "local-first software, rust";
const POST = "Local-first apps start fast because no server is in the way.";
const button = (scope, name) => scope.getByRole("button", { name, exact: true });

async function finishSetup({ page, save }, isRecorded = false) {
  const keep = (name) => (isRecorded ? save(name) : undefined);
  const dialog = page.getByRole("dialog");
  await button(page, "Take the 1 minute tour").waitFor();
  await keep("welcome");
  await button(page, "Take the 1 minute tour").click();
  while (!(await button(page, "Continue to setup").isVisible())) await button(page, "Next").click();
  await button(page, "Continue to setup").click();

  const confirm = button(dialog, "Confirm and continue");
  assert.ok(await confirm.isDisabled(), "The rules can be confirmed without the check box");
  await keep("rules");
  await dialog.getByRole("checkbox").check();
  await confirm.click();

  await dialog.getByLabel("Niche topics").fill(NICHE);
  await button(dialog, "Save and continue").click();
  await dialog.getByRole("heading", { name: "Set up the X browser window" }).waitFor();
  await button(dialog, "Skip for now").click();
  await dialog.getByRole("heading", { name: "Connect an AI" }).waitFor();
  await button(dialog, "Skip for now").click();
  await button(dialog, "Finish setup").click();
  await dialog.waitFor({ state: "hidden" });
}

async function driveOnboarding(app) {
  const { page, save, open } = app;
  await page.getByRole("button", { name: "Scout locked" }).waitFor();
  await finishSetup(app, true);
  await button(page, "Scout").waitFor();
  await save("unlocked");
  await page.reload();
  await button(page, "Scout").waitFor();
  assert.equal(await page.getByRole("dialog").count(), 0, "The setup opens again after a restart");
  await open("Settings");
  assert.equal(await page.getByLabel("Niche topics").inputValue(), NICHE);
  await save("topics-after-restart");
}

async function openHashtagPolicy({ page, open }) {
  await open("Style");
  await page.locator("summary", { hasText: "Limits" }).click();
  return page.getByLabel("Hashtag policy");
}

async function driveSettings(app) {
  const { page, save, open } = app;
  await finishSetup(app);
  await open("Settings");
  await page.getByLabel("Accounts to avoid").fill("@spam_account");
  await button(page, "Save preferences").click();
  await page.getByRole("status").filter({ hasText: /^Saved$/ }).waitFor();
  await save("preferences-saved");

  const policy = await openHashtagPolicy(app);
  assert.equal(await policy.inputValue(), "none");
  await policy.selectOption({ label: "Max 1 hashtag" });
  await save("max-1-hashtag-selected");
  await button(page, "Save").click();
  await page.getByText("Saved Style Guide v1.").waitFor();
  await page.locator("summary", { hasText: "Version history" }).click();
  const version = page.getByRole("listitem").filter({ hasText: "v1 Active" });
  await button(version, "Show changes").click();
  await page.getByText(/hashtag.*max_1/i).scrollIntoViewIfNeeded();
  await save("version-saved");

  await page.reload();
  assert.equal(await (await openHashtagPolicy(app)).inputValue(), "max_1", "The hashtag policy is lost after a restart");
  await save("max-1-hashtag-after-restart");
  await open("Settings");
  assert.equal(await page.getByLabel("Accounts to avoid").inputValue(), "spam_account");
}

async function driveCreator(app) {
  const { page, save, open } = app;
  await finishSetup(app);
  await open("Creator");
  await page.getByRole("radio").first().click();
  await button(page, "Start blank").click();
  const draft = page.getByRole("article", { name: "Draft" });
  assert.ok(await button(draft, "Queue").isDisabled(), "An empty draft can go to the queue");
  await draft.getByLabel("Post text").fill("x".repeat(281));
  await draft.getByText("281/280").waitFor();
  assert.ok(await button(draft, "Post").isDisabled(), "A text above the limit can be posted");
  await save("text-too-long");

  await draft.getByLabel("Post text").fill(POST);
  await button(draft, "Queue").click();
  const queue = page.getByRole("region", { name: "Queue" });
  await queue.getByText(POST).waitFor();
  await queue.getByRole("heading", { name: "Queue · 1" }).waitFor();
  await save("draft-in-queue");

  await button(queue, "Post").click();
  const dialog = page.getByRole("dialog", { name: "Post this to X?" });
  await dialog.getByText(POST).waitFor();
  await save("confirmation");
  await button(dialog, "Back").click();
  await dialog.waitFor({ state: "hidden" });
  await queue.getByRole("heading", { name: "Queue · 1" }).waitFor();

  await button(queue, "Remove").click();
  await queue.getByText(POST).waitFor({ state: "hidden" });
  await save("removed-from-queue");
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
  for (const row of rows) assert.ok(shown.some((text) => text.includes(row.split(",")[0])), `The screen does not show ${row}`);
}

export const FEATURES = {
  onboarding: { drive: driveOnboarding, rust: ["onboarding::", "storage::repo::"] },
  settings: { drive: driveSettings, rust: ["style::", "storage::repo::"], contract: true },
  "creator-queue": { drive: driveCreator, rust: ["creator::drafts::", "creator::queue::"] },
  analytics: { drive: driveAnalytics, rust: ["analytics::csv::", "analytics::dashboard::", "analytics::sandbox::"] },
};
