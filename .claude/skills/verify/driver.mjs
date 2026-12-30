import { execFileSync, spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as wait } from "node:timers/promises";
import { build } from "vite";
import { openApp } from "./app.mjs";
import { FEATURES } from "./features.mjs";

const ROOT = path.resolve(import.meta.dirname, "../../..");
const STATE = path.join(ROOT, ".verify");
const DIST = path.join(STATE, "dist");
const EVIDENCE = path.join(STATE, "evidence");
const RUN_FILE = path.join(STATE, "run.json");
const VITE = path.join(ROOT, "node_modules/vite/bin/vite.js");
const START_LIMIT_MS = 20_000;

class CannotRun extends Error {}

function readRun() {
  return fs.existsSync(RUN_FILE) ? JSON.parse(fs.readFileSync(RUN_FILE, "utf8")) : null;
}

function isOurProcess(run) {
  const { stdout } = spawnSync("ps", ["-ww", "-o", "command=", "-p", String(run.pid)], { encoding: "utf8" });
  return stdout.includes(VITE) && stdout.includes(`--port ${run.port}`);
}

function hashSources() {
  const files = ["index.html", "vite.config.ts", "package.json", "src-tauri/src/onboarding/rules_of_engagement.md"];
  const sources = fs.readdirSync(path.join(ROOT, "src"), { recursive: true }).map((name) => path.join("src", name));
  const hash = createHash("sha256");
  for (const file of [...files, ...sources.sort()]) {
    const full = path.join(ROOT, file);
    if (fs.statSync(full).isFile()) hash.update(file).update(fs.readFileSync(full));
  }
  return hash.digest("hex");
}

function findFreePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

async function inspect() {
  const run = readRun();
  if (!run) return ["not started. Run launch"];
  if (!isOurProcess(run)) return [`process ${run.pid} is not our server. Run stop, then launch`];
  const problems = [];
  const page = await fetch(run.url).then((response) => response.text(), (error) => `no answer: ${error.message}`);
  if (page !== fs.readFileSync(path.join(DIST, "index.html"), "utf8")) problems.push(`${run.url} does not serve the build of this checkout`);
  if (run.sources !== hashSources()) problems.push("the sources changed after launch. Run stop, then launch");
  return problems;
}

async function launch() {
  const before = readRun();
  if (before && isOurProcess(before)) {
    const problems = await inspect();
    if (problems.length) throw new CannotRun(problems.join("\n"));
    console.log(`Already started: ${before.url}`);
    return 0;
  }
  fs.mkdirSync(STATE, { recursive: true });
  const sources = hashSources();
  await build({ root: ROOT, logLevel: "error", build: { outDir: DIST, emptyOutDir: true } });
  const port = await findFreePort();
  const log = fs.openSync(path.join(STATE, "server.log"), "w");
  const args = [VITE, "preview", "--outDir", DIST, "--host", "127.0.0.1", "--port", String(port), "--strictPort"];
  const server = spawn(process.execPath, args, { cwd: ROOT, detached: true, stdio: ["ignore", log, log] });
  server.unref();
  const run = { pid: server.pid, port, url: `http://127.0.0.1:${port}/`, sources };
  fs.writeFileSync(RUN_FILE, JSON.stringify(run));
  const deadline = Date.now() + START_LIMIT_MS;
  while ((await inspect()).length) {
    if (Date.now() > deadline || server.exitCode !== null) {
      stop();
      throw new CannotRun(`The server did not start. Read ${path.join(STATE, "server.log")}`);
    }
    await wait(100);
  }
  try {
    const app = await openApp({ url: run.url, dir: path.join(STATE, "launch") });
    await app.page.getByRole("button", { name: "Take the 1 minute tour" }).waitFor().finally(app.close);
  } catch (error) {
    stop();
    throw new CannotRun(`The app did not show its first screen: ${error.message}`);
  }
  console.log(`Started: ${run.url} (process ${run.pid})`);
  return 0;
}

async function doctor() {
  const problems = await inspect();
  if (problems.length) {
    console.log(problems.map((problem) => `RED ${problem}`).join("\n"));
    return 1;
  }
  const { pid, url } = readRun();
  console.log(`ok  process ${pid}, ${url}, build of ${ROOT}\nok  browser preview: no X account, no login, no desktop window`);
  return 0;
}

function runChecked(dir, name, command, args, options) {
  const { status, stdout, stderr, error } = spawnSync(command, args, { encoding: "utf8", ...options });
  if (error) throw new CannotRun(`${command} did not start: ${error.message}`);
  fs.writeFileSync(path.join(dir, `${name}.txt`), `$ ${command} ${args.join(" ")}\n${stdout}${stderr}`);
  if (status !== 0) throw new Error(`${name} failed, read ${path.join(dir, `${name}.txt`)}`);
  return stdout;
}

function checkRust(dir, filters) {
  const home = fs.mkdtempSync(path.join(STATE, "home-"));
  const env = {
    ...process.env,
    HOME: home,
    CARGO_HOME: process.env.CARGO_HOME ?? path.join(os.homedir(), ".cargo"),
    RUSTUP_HOME: process.env.RUSTUP_HOME ?? path.join(os.homedir(), ".rustup"),
  };
  try {
    const output = runChecked(dir, "rust", "cargo", ["test", "--locked", "--lib", "--", ...filters], { cwd: path.join(ROOT, "src-tauri"), env });
    for (const filter of filters) {
      if (!output.includes(`test ${filter}`)) throw new Error(`No Rust test starts with ${filter}`);
    }
  } finally {
    fs.rmSync(home, { recursive: true });
  }
}

async function driveFeature(id, url) {
  const dir = path.join(EVIDENCE, id);
  fs.mkdirSync(dir, { recursive: true });
  const { drive, rust, contract } = FEATURES[id];
  const app = await openApp({ url, dir });
  try {
    await drive(app);
    app.checkIsolation();
  } catch (error) {
    await app.save("failure").catch((reason) => app.note(`No evidence of the failure: ${reason.message}`));
    throw error;
  } finally {
    await app.close();
  }
  if (contract) runChecked(dir, "contract", path.join(ROOT, "node_modules/.bin/vitest"), ["run", "contract"], { cwd: ROOT });
  if (rust.length) checkRust(dir, rust);
}

async function drive(ids) {
  const unknown = ids.find((id) => !FEATURES[id]);
  if (unknown) throw new CannotRun(`Unknown feature ${unknown}. Known: ${Object.keys(FEATURES).join(", ")}`);
  const problems = await inspect();
  if (problems.length) throw new CannotRun(problems.join("\n"));
  const { url } = readRun();
  fs.rmSync(EVIDENCE, { recursive: true, force: true });
  let failed = 0;
  for (const id of ids.length ? ids : Object.keys(FEATURES)) {
    const started = performance.now();
    const seconds = () => `${((performance.now() - started) / 1000).toFixed(1)} s`;
    try {
      await driveFeature(id, url);
      console.log(`ok  ${id} (${seconds()})`);
    } catch (error) {
      if (error instanceof CannotRun) throw error;
      failed++;
      console.log(`RED ${id} (${seconds()})\n${error.message}`);
    }
  }
  return failed ? 1 : 0;
}

function evidence() {
  const files = fs.existsSync(EVIDENCE) ? fs.readdirSync(EVIDENCE, { recursive: true }).map((name) => path.join(EVIDENCE, name)) : [];
  const paths = files.filter((file) => fs.statSync(file).isFile()).sort();
  console.log(paths.length ? paths.join("\n") : "No evidence. Run drive");
  return paths.length ? 0 : 1;
}

function stop() {
  const run = readRun();
  if (run && isOurProcess(run)) execFileSync("kill", [String(run.pid)]);
  fs.rmSync(RUN_FILE, { force: true });
  console.log(run ? `Stopped process ${run.pid}` : "Nothing to stop");
  return 0;
}

const VERBS = { launch, doctor, drive, evidence, stop };
const [verb, ...args] = process.argv.slice(2);
try {
  if (!VERBS[verb]) throw new CannotRun(`Use: verify ${Object.keys(VERBS).join("|")}`);
  process.exitCode = await VERBS[verb](args);
} catch (error) {
  console.error(`verify ${verb ?? ""} could not run. ${error instanceof CannotRun ? error.message : error.stack}`);
  process.exitCode = 2;
}
