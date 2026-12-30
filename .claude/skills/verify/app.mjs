import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { webkit } from "playwright-core";

const SUPPORT = path.join(os.homedir(), "Library/Application Support");
const OWNER_DIRS = [path.join(SUPPORT, "social-growth-helper"), path.join(SUPPORT, "Google/Chrome"), path.join(os.homedir(), ".local/share/social-growth-helper"), path.join(os.homedir(), ".config/google-chrome")];
const NO_NETWORK = { server: "http://127.0.0.1:9", bypass: "127.0.0.1" };

function ignoreTheNetworkOfThisComputer() {
  Object.defineProperty(Navigator.prototype, "onLine", { get: () => true, configurable: true });
  for (const name of ["online", "offline"]) window.addEventListener(name, (event) => event.isTrusted && event.stopImmediatePropagation());
}

function listOwnerFiles(profile) {
  const { stdout: pids } = spawnSync("pgrep", ["-f", profile], { encoding: "utf8" });
  const list = pids.trim().split("\n").join(",");
  assert.ok(list, "The process of the test browser is not there");
  const { stdout, error } = spawnSync("lsof", ["-a", "-p", list, "-Fn"], { encoding: "utf8", maxBuffer: 1 << 28 });
  assert.ok(!error && stdout.includes("\nn/"), "lsof cannot show the files of the test browser");
  return stdout.split("\n").filter((line) => OWNER_DIRS.some((dir) => line.startsWith(`n${dir}/`)));
}

function findHiddenContent() {
  const dialog = document.querySelector("dialog[open]");
  const content = dialog?.querySelector("[data-scrolls]");
  const hasRoom = dialog?.getBoundingClientRect().height < window.innerHeight * 0.85;
  return content && hasRoom && content.scrollHeight > content.clientHeight + 1 ? `The dialog shows ${content.clientHeight} of ${content.scrollHeight} px of its content` : null;
}

export async function openApp({ url, dir }) {
  fs.mkdirSync(dir, { recursive: true });
  const profile = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), "sgh-verify-webkit-"));
  const context = await webkit.launchPersistentContext(profile, { headless: true, proxy: NO_NETWORK, viewport: { width: 1280, height: 900 } });
  const page = context.pages()[0];
  page.setDefaultTimeout(10_000);
  const notes = [];
  const errors = [];
  let count = 0;
  const note = (text) => {
    notes.push(text);
    fs.writeFileSync(path.join(dir, "steps.txt"), `${notes.join("\n")}\n`);
  };
  page.on("pageerror", (error) => errors.push(error.message));
  await page.route((address) => address.origin !== new URL(url).origin && address.protocol.startsWith("http"), (route) => {
    note(`blocked: ${route.request().url()}`);
    return route.abort();
  });
  await page.addInitScript(ignoreTheNetworkOfThisComputer);
  await page.goto(url);

  return {
    page,
    dir,
    note,
    async save(name) {
      const file = path.join(dir, `${String(++count).padStart(2, "0")}-${name}`);
      await page.screenshot({ path: `${file}.png`, animations: "disabled" });
      fs.writeFileSync(`${file}.aria.txt`, await page.locator("body").ariaSnapshot());
      note(`saved: ${path.basename(file)}`);
      assert.equal(await page.evaluate(findHiddenContent), null, name);
    },
    open: (section) => page.getByRole("navigation", { name: "Main" }).getByRole("button", { name: section }).click(),
    checkIsolation() {
      assert.deepEqual(errors, [], "The page had errors");
      assert.deepEqual(listOwnerFiles(profile), [], "The test browser opened files of the owner");
      note("isolation: the test browser has no open file in the data directories of the owner");
    },
    async close() {
      await context.close();
      fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
    },
  };
}
