import assert from "node:assert/strict";
import fs from "node:fs";
import { readLook } from "./look.mjs";
import { button, finishSetup, TAB, tab } from "./page.mjs";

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
      await page.keyboard.press(TAB);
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

export async function driveAnalytics(app) {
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
