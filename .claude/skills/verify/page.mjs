import assert from "node:assert/strict";

export const NICHE = "local-first software, rust";

export const button = (scope, name) => scope.getByRole("button", { name, exact: true });
export const tab = (page, name) => page.getByRole("tab", { name, exact: true });
export const readTheList = (page) => page.waitForTimeout(600);
export const heading = (page, name) => page.getByRole("heading", { name, exact: true });

export async function finishSetup({ page, save }, isRecorded = false) {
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
