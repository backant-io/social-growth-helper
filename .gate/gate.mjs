#!/usr/bin/env node
import { spawn, spawnSync } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { GateError, matcher, parseConfig, parseJson } from "./config.mjs";
import { formatHelp, USAGE } from "./help.mjs";
import { baseId, proveProjectRules, readRules, STRICT_RULES, TOOL_MESSAGES, writeAstGrepConfig, writeRules } from "./rules.mjs";
import { findTool, runTool } from "./tools.mjs";
import { compareTypeConfigs } from "./types.mjs";

const GATE_DIR = import.meta.dirname;
const MAX_BUFFER = 1 << 30;
const TAIL_LINES = 40;
const SHOWN_PER_RULE = 10;
const FILES_PER_RUN = 1000;
const FETCH_HINT = "Run git fetch origin, or set fetch-depth: 0 for actions/checkout in CI.";

const TYPE_CONFIG = /(^|\/)tsconfig[^/]*\.json$/;
const HIDDEN = /(^|\/)\.[^/]+\//;
const SCRIPT = /\.[cm]?[jt]sx?$/;
const LINTED = /\.([cm]?[jt]sx?|rs|pyi?|swift)$/;
const SIZED = /\.([cm]?[jt]sx?|rs|pyi?|swift|css|scss|vue|svelte|sh)$/;
const MACHINE_MADE = /[.-]min\.|\.(generated|gen)\.|(^|\/)(generated|__generated__|node_modules)\//;
const TEST_FILE =
  /(^|\/)(tests?|__tests__|e2e|\w*Tests)\/|[._-](test|spec|e2e)\.\w+$|(^|\/)test_[^/]+\.py$|(^|[/_])tests?\.rs$|Tests?\.swift$/;
const NOT_PRODUCT =
  /^(\.gate|gate-rules|\.github|\.circleci|\.claude|\.cursor)\/|^gate\.json$|\.md$|(^|\/)(package(-lock)?\.json|npm-shrinkwrap\.json|pnpm-(lock|workspace)\.yaml|yarn\.lock|bun\.lockb?|Cargo\.(toml|lock)|pyproject\.toml|uv\.lock|poetry\.lock|requirements[^/]*\.txt|Package\.(swift|resolved)|\.gitlab-ci\.yml|\.gitignore|\.npmrc)$/;
const HIDING_COMMENT = /\b(eslint|oxlint|ast-grep)-(disable|ignore)/g;

for (const name of Object.keys(process.env)) {
  if (/^GIT_(DIR|WORK_TREE|INDEX_FILE|PREFIX|OBJECT_DIRECTORY|ALTERNATE_OBJECT_DIRECTORIES)$/.test(name)) {
    delete process.env[name];
  }
}

function runGit(args, { env, input, cwd } = {}) {
  return spawnSync("git", ["-c", "core.quotePath=false", ...args], {
    cwd,
    input,
    env: { ...process.env, ...env },
    encoding: "utf8",
    maxBuffer: MAX_BUFFER,
  });
}

function git(args, options) {
  const result = runGit(args, options);
  if (result.status !== 0) {
    throw new GateError(`git ${args[0]} failed: ${(result.stderr || result.error?.message || "").trim()}`);
  }
  return result.stdout.trimEnd();
}

function gitOrNull(args, options) {
  const result = runGit(args, options);
  return result.status === 0 ? result.stdout.trimEnd() : null;
}

function captureWorkingTree(root, scratch) {
  const index = path.join(scratch, "index");
  const objects = path.join(scratch, "objects");
  fs.mkdirSync(objects);
  const realIndex = path.resolve(root, git(["rev-parse", "--git-path", "index"], { cwd: root }));
  if (fs.existsSync(realIndex)) {
    fs.copyFileSync(realIndex, index);
    const wholeSecond = Math.floor(fs.statSync(realIndex).mtimeMs / 1000);
    fs.utimesSync(index, wholeSecond, wholeSecond);
  }
  const env = {
    GIT_INDEX_FILE: index,
    GIT_OBJECT_DIRECTORY: objects,
    GIT_ALTERNATE_OBJECT_DIRECTORIES: path.resolve(root, git(["rev-parse", "--git-path", "objects"], { cwd: root })),
  };
  git(["add", "-A"], { cwd: root, env });
  return { env, tree: git(["write-tree"], { cwd: root, env }) };
}

function readConfig(root) {
  const file = path.join(root, "gate.json");
  if (!fs.existsSync(file)) throw new GateError("gate.json is missing. Run bin/sync from code-foundations.");
  return parseConfig(fs.readFileSync(file, "utf8"), "gate.json");
}

function resolveBaseRef(root, ref) {
  const tip = gitOrNull(["rev-parse", "--verify", "--quiet", `${ref}^{commit}`], { cwd: root });
  if (!tip) throw new GateError(`The base ${ref} does not exist here. ${FETCH_HINT}`);
  const fullName = gitOrNull(["rev-parse", "--symbolic-full-name", ref], { cwd: root }) ?? "";
  const isRemote = fullName.startsWith("refs/remotes/");
  const isEarlierCommit =
    /^([0-9a-f]{40}|[0-9a-f]{64})$/.test(ref) &&
    tip !== git(["rev-parse", "HEAD"], { cwd: root }) &&
    gitOrNull(["merge-base", "--is-ancestor", tip, "HEAD"], { cwd: root }) !== null;
  if (!isRemote && !isEarlierCommit) {
    throw new GateError(`${ref} cannot be the base. Use a remote branch, for example origin/main, or the full hash of an earlier commit of HEAD, for example the commit before the push.`);
  }
  return tip;
}

function findTrustedTip(root, explicitRef) {
  if (explicitRef && !/^0+$/.test(explicitRef)) return resolveBaseRef(root, explicitRef);
  const remoteHead = gitOrNull(["rev-parse", "--verify", "--quiet", "origin/HEAD^{commit}"], { cwd: root });
  const trunk = resolveBaseRef(root, remoteHead ? "origin/HEAD" : "origin/main");
  const trustedConfig = gitOrNull(["cat-file", "blob", `${trunk}:gate.json`], { cwd: root });
  const ref = trustedConfig && parseConfig(trustedConfig, "gate.json of the base").base;
  return ref ? resolveBaseRef(root, ref) : trunk;
}

function findBase(root, explicitRef, tree) {
  const inRoot = { cwd: root };
  const tip = findTrustedTip(root, explicitRef);
  const head = git(["rev-parse", "HEAD"], inRoot);
  const mergeBase = gitOrNull(["merge-base", head, tip], inRoot);
  if (!mergeBase) throw new GateError(`HEAD and the base ${explicitRef ?? tip} have no merge base. ${FETCH_HINT}`);
  const isClean = git(["rev-parse", "HEAD^{tree}"], inRoot) === tree;
  if (mergeBase !== head || !isClean) return mergeBase;
  const parent = gitOrNull(["rev-parse", "--verify", "--quiet", "HEAD^1"], inRoot);
  if (parent) return parent;
  if (git(["rev-parse", "--is-shallow-repository"], inRoot) === "true") {
    throw new GateError(`The commit before HEAD is not here. ${FETCH_HINT}`);
  }
  return git(["hash-object", "-t", "tree", "--stdin"], { ...inRoot, input: "" });
}

function listChanges(root, base, { env, tree }) {
  const fields = git(["diff-tree", "-r", "-M", "-z", "--name-status", base, tree], { cwd: root, env }).split("\0");
  const changes = [];
  while (fields.length > 1) {
    const status = fields.shift()[0];
    const first = fields.shift();
    if (status === "A") changes.push({ old: null, new: first });
    else if (status === "D") changes.push({ old: first, new: null });
    else changes.push({ old: first, new: status === "R" ? fields.shift() : first });
  }
  return changes;
}

function listFiles(root, treeish, env) {
  return git(["ls-tree", "-r", "-z", "--name-only", treeish], { cwd: root, env }).split("\0").filter(Boolean);
}

function extractFiles({ root, scratch, name, treeish, env, files }) {
  const dir = path.join(scratch, name);
  const indexEnv = { ...env, GIT_INDEX_FILE: path.join(scratch, `${name}.index`) };
  fs.mkdirSync(dir);
  git(["read-tree", treeish], { cwd: root, env: indexEnv });
  git(["checkout-index", "-z", "--stdin", `--prefix=${dir}/`], { cwd: root, env: indexEnv, input: files.join("\0") });
  for (const file of files.filter((name) => LINTED.test(name) && isRegularFile(dir, name))) {
    const full = path.join(dir, file);
    const text = fs.readFileSync(full, "utf8");
    const exposed = text.replace(HIDING_COMMENT, "$1_$2");
    if (exposed !== text) fs.writeFileSync(full, exposed);
  }
  return dir;
}

function isRegularFile(dir, file) {
  return fs.lstatSync(path.join(dir, file), { throwIfNoEntry: false })?.isFile() ?? false;
}

function linkNodeModules(root, dir, files) {
  for (const manifest of files.filter((file) => path.basename(file) === "package.json")) {
    const real = path.join(root, path.dirname(manifest), "node_modules");
    const link = path.join(dir, path.dirname(manifest), "node_modules");
    if (fs.existsSync(real) && !fs.existsSync(link)) fs.symlinkSync(fs.realpathSync(real), link);
  }
}

function findMissingModules(root, dir, files) {
  const hasModules = (folder) =>
    fs.existsSync(path.join(root, folder, "node_modules")) || (folder !== "." && hasModules(path.dirname(folder)));
  return files.filter((file) => {
    if (path.basename(file) !== "package.json" || !isRegularFile(dir, file)) return false;
    const { dependencies, devDependencies } = parseJson(fs.readFileSync(path.join(dir, file), "utf8"), file);
    return Object.keys({ ...dependencies, ...devDependencies }).length > 0 && !hasModules(path.dirname(file));
  });
}

function listNames(files) {
  return files.slice(0, 3).join(", ") + (files.length > 3 ? ` and ${files.length - 3} more` : "");
}

function readAddedLines(root, { env }, oldBlob, newBlob) {
  const diff = git(["diff", "-U0", "--text", "--no-color", "--no-ext-diff", "--no-textconv", oldBlob, newBlob], { cwd: root, env });
  const hunks = [...diff.matchAll(/^@@ -\S+ \+(\d+)(?:,(\d+))? @@/gm)];
  const [oldId, newId] = git(["rev-parse", oldBlob, newBlob], { cwd: root, env }).split("\n");
  if (!hunks.length && oldId !== newId) return [[1, Infinity]];
  return hunks.map(([, start, count = "1"]) => [Number(start), Number(start) + Number(count)]);
}

function makeAddedLineCheck({ root, base, working, changes, wasChecked }) {
  const oldNames = new Map(changes.filter((change) => change.new).map((change) => [change.new, change.old]));
  const addedIn = new Map();
  return ({ rule, file, line, endLine = line }) => {
    if (!oldNames.has(file)) return false;
    const old = oldNames.get(file);
    if (!old || !wasChecked(rule, old, file)) return true;
    if (!addedIn.has(file)) addedIn.set(file, readAddedLines(root, working, `${base}:${old}`, `${working.tree}:${file}`));
    return addedIn.get(file).some(([start, end]) => endLine >= start && line < end);
  };
}

async function scanWithAstGrep({ tool, ruleDir, dir, files }) {
  const config = writeAstGrepConfig(dir, { ruleDirs: [ruleDir], languageGlobs: { tsx: ["*.js", "*.jsx", "*.mjs", "*.cjs"] } });
  const present = files.filter((file) => isRegularFile(dir, file));
  const violations = [];
  for (let start = 0; start < present.length; start += FILES_PER_RUN) {
    const args = ["scan", "-c", config, "--json=compact", "--off=unused-suppression", "--", ...present.slice(start, start + FILES_PER_RUN)];
    const { stdout } = await runTool(tool, args, dir);
    for (const match of parseJson(stdout, "ast-grep")) {
      violations.push({
        rule: baseId(match.ruleId),
        file: match.file,
        line: match.range.start.line + 1,
        endLine: match.range.end.line + (match.range.end.column > 0 ? 1 : 0),
        text: match.lines.split("\n")[0].trim(),
        message: match.message,
        match: match.text,
      });
    }
  }
  return violations;
}

function checkBoundary(violation, boundaries) {
  if (violation.rule !== "boundary") return [violation];
  const { file, match: source } = violation;
  const target = source.startsWith(".") ? path.posix.join(path.posix.dirname(file), source) : source;
  const spellings = ["", ".ts", ".tsx", ".js", "/index.ts", "/index.tsx"].map((end) => target + end);
  return boundaries
    .filter(({ from, to }) => matcher([from])(file) && spellings.some(matcher([to])))
    .map(({ message }) => ({ ...violation, message }));
}

async function scanWithOxlint(tool, dir) {
  const args = ["-c", path.join(GATE_DIR, "oxlint.json"), "--type-aware", "--disable-nested-config", "--ignore-pattern=**/node_modules/**", "-f", "json", "."];
  const { stdout } = await runTool(tool, args, dir);
  const { diagnostics } = parseJson(stdout, "oxlint");
  if (!Array.isArray(diagnostics)) throw new GateError("oxlint gave JSON without diagnostics.");
  const linesOf = new Map();
  return diagnostics.map(({ code, filename, labels, message, help }) => {
    const rule = code?.match(/\((.+)\)$/)?.[1] ?? "syntax-error";
    const line = labels[0]?.span.line ?? 1;
    if (!linesOf.has(filename)) linesOf.set(filename, fs.readFileSync(path.join(dir, filename), "utf8").split("\n"));
    return {
      rule,
      file: filename,
      line,
      text: linesOf.get(filename)[line - 1]?.trim() ?? "",
      message: TOOL_MESSAGES[rule]?.replace("{detail}", message) ?? [message, help].filter(Boolean).join(": "),
    };
  });
}

function oxlintCacheFile(root, tool, base, files) {
  const hash = createHash("sha256").update(base).update(root).update(String(fs.statSync(tool).mtimeMs));
  for (const name of ["gate.mjs", "types.mjs", "oxlint.json", "messages.json"]) hash.update(fs.readFileSync(path.join(GATE_DIR, name)));
  for (const manifest of files.filter((file) => path.basename(file) === "package.json")) {
    const modules = path.join(root, path.dirname(manifest), "node_modules");
    hash.update(`${manifest}:${fs.statSync(modules, { throwIfNoEntry: false })?.mtimeMs}`);
  }
  const gitDir = path.resolve(root, git(["rev-parse", "--git-common-dir"], { cwd: root }));
  return path.join(gitDir, "foundations-gate-cache", `${hash.digest("hex")}.json`);
}

function readCache(file) {
  if (!fs.existsSync(file)) return null;
  try {
    const violations = JSON.parse(fs.readFileSync(file, "utf8"));
    const isIntact = Array.isArray(violations) && violations.every((item) => typeof item?.rule === "string" && typeof item.file === "string");
    return isIntact ? violations : null;
  } catch (error) {
    if (error instanceof SyntaxError) return null;
    throw error;
  }
}

async function scanBaseWithOxlint(cacheFile, scan) {
  const cached = readCache(cacheFile);
  if (cached) return cached;
  const violations = await scan();
  const dir = path.dirname(cacheFile);
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  fs.chmodSync(dir, 0o700);
  const partial = `${cacheFile}.${randomUUID()}`;
  fs.writeFileSync(partial, JSON.stringify(violations), { flag: "wx", mode: 0o600 });
  fs.renameSync(partial, cacheFile);
  return violations;
}

async function scanBothSides({ root, scratch, config, rules, base, working, changes }) {
  const isIgnored = matcher(config.ignore);
  const isLinted = (file) => file && LINTED.test(file) && !MACHINE_MADE.test(file) && !file.startsWith(".gate/") && !isIgnored(file);
  const sides = [
    { name: "old", treeish: base, changed: changes.map((change) => change.old).filter(isLinted) },
    { name: "new", treeish: working.tree, changed: changes.map((change) => change.new).filter(isLinted) },
  ];
  const notes = [];
  const touched = changes.flatMap((change) => [change.old, change.new]).filter((file) => file && !file.startsWith(".gate/"));
  const excluded = [...new Set(touched.filter((file) => LINTED.test(file) && !isLinted(file)))];
  if (excluded.length) notes.push(`No rule scanned these changed files, because they are ignored or generated: ${listNames(excluded)}.`);
  const hasScripts = touched.some((file) => (SCRIPT.test(file) && isLinted(file)) || (TYPE_CONFIG.test(file) && !isIgnored(file)));
  if (!hasScripts) notes.push("The oxlint rules did not run, because no TypeScript, JavaScript or tsconfig file to check changed.");
  if (!hasScripts && sides.every(({ changed }) => !changed.length)) return { before: [], after: [], onAddedLines: [], notes };
  const astGrep = findTool(root, config, "ast-grep");
  const oxlint = hasScripts && findTool(root, config, "oxlint");
  const ruleDir = writeRules(scratch, rules, config.boundaries.length > 0);

  const scanSide = async ({ name, treeish, changed }) => {
    const project = hasScripts
      ? listFiles(root, treeish, working.env).filter((file) => !HIDDEN.test(file) && (SCRIPT.test(file) || /(?<!-lock)\.json$/.test(file)))
      : [];
    const files = [...new Set([...changed, ...project])];
    const dir = extractFiles({ root, scratch, name, treeish, env: working.env, files });
    const scanProject = async () => {
      if (!project.some((file) => SCRIPT.test(file))) return [];
      linkNodeModules(root, dir, project);
      const missing = name === "new" ? findMissingModules(root, dir, project).filter((file) => !isIgnored(file)) : [];
      if (missing.length) notes.push(`The type rules see less, because the dependencies are not installed: ${listNames(missing)}.`);
      return scanWithOxlint(oxlint, dir);
    };
    const cacheFile = hasScripts && oxlintCacheFile(root, oxlint, base, project);
    const [own, whole] = await Promise.all([
      scanWithAstGrep({ tool: astGrep, ruleDir, dir, files: changed }),
      name === "old" && hasScripts ? scanBaseWithOxlint(cacheFile, scanProject) : scanProject(),
    ]);
    if (name === "new") {
      const links = changed.filter((file) => !isRegularFile(dir, file));
      if (links.length) notes.push(`No rule scanned these changed files, because they are links: ${listNames(links)}.`);
      const hidden = changed.filter((file) => SCRIPT.test(file) && HIDDEN.test(file));
      if (hidden.length) notes.push(`The oxlint rules do not read hidden folders: ${listNames(hidden)}.`);
    }
    const scripts = project.filter((file) => SCRIPT.test(file));
    return { own: own.flatMap((violation) => checkBoundary(violation, config.boundaries)), whole, scripts };
  };
  const [old, now] = await Promise.all(sides.map(scanSide));
  const isCounted = ({ rule, file }) => {
    const setting = config.rules[rule];
    return setting !== "off" && !matcher(setting?.allow)(file) && !MACHINE_MADE.test(file) && !isIgnored(file);
  };
  const isSameLanguage = (old, file) => (SCRIPT.test(old) && SCRIPT.test(file)) || path.extname(old) === path.extname(file);
  const wasChecked = (rule, old, file) =>
    isLinted(old) && isCounted({ rule, file: old }) && isSameLanguage(old, file) && (STRICT_RULES.has(rule) || !HIDDEN.test(old));
  const isAddedLine = makeAddedLineCheck({ root, base, working, changes, wasChecked });
  const isStrict = ({ rule }) => STRICT_RULES.has(rule);
  const types = compareTypeConfigs({
    old,
    now,
    isIgnored: (file) => isIgnored(file) || MACHINE_MADE.test(file),
    oldNameOf: (file) => changes.find((change) => change.new === file)?.old ?? file,
    isAddedLine,
  });
  return {
    before: [...old.own, ...types.before].filter((violation) => isCounted(violation) && !isStrict(violation)),
    after: [...now.own, ...types.after].filter((violation) => isCounted(violation) && !isStrict(violation)),
    onAddedLines: [
      ...now.own.filter((violation) => isStrict(violation) && isAddedLine(violation)),
      ...types.onAddedLines,
    ].filter(isCounted),
    notes: [...notes, ...types.notes],
  };
}

function findIncreases({ before, after }, changes) {
  const changed = new Set(changes.map((change) => change.new));
  return Object.entries(Object.groupBy(after, ({ rule }) => rule)).flatMap(([rule, now]) => {
    const past = before.filter((violation) => violation.rule === rule);
    if (now.length <= past.length) return [];
    const known = past.map(({ text }) => text);
    const fresh = now.filter(({ text }) => {
      const index = known.indexOf(text);
      if (index >= 0) known.splice(index, 1);
      return index < 0;
    });
    fresh.sort((a, b) => Number(changed.has(b.file)) - Number(changed.has(a.file)));
    const violations = fresh.map(({ file, line, text, message }) => ({ file, line, text, message }));
    return [{ rule, before: past.length, after: now.length, violations }];
  });
}

function groupByRule(violations) {
  return Object.entries(Object.groupBy(violations, ({ rule }) => rule)).map(([rule, group]) => ({
    rule,
    violations: group.map(({ file, line, text, message }) => ({ file, line, text, message })),
  }));
}

function countLines(text) {
  return text.split("\n").length - (text.endsWith("\n") ? 1 : 0);
}

function findLargeFiles(changes, config, readOld, readNew) {
  const isExempt = matcher([...config.ignore, ...(config.rules["file-size"]?.allow ?? [])]);
  const violations = changes.flatMap(({ old, new: file }) => {
    const isLimited = (name) => name && SIZED.test(name) && !MACHINE_MADE.test(name) && !name.startsWith(".gate/") && !isExempt(name);
    if (!isLimited(file)) return [];
    const after = countLines(readNew(file));
    const before = isLimited(old) ? countLines(readOld(old)) : 0;
    if (after <= config.maxLines || after <= before) return [];
    const message = `This file has ${after} lines (before: ${before}, limit: ${config.maxLines}). Move one responsibility into its own module first.`;
    return [{ file, line: config.maxLines + 1, text: "", message }];
  });
  return violations.length ? [{ rule: "file-size", violations }] : [];
}

function findGateTampering(changes) {
  const touched = (change) => [change.old, change.new].filter(Boolean);
  const guarded = changes.filter(
    (change) =>
      touched(change).some((file) => file.startsWith(".gate/") || file === "gate.json") || change.old?.startsWith("gate-rules/"),
  );
  const product = changes.flatMap(touched).filter((file) => !NOT_PRODUCT.test(file));
  if (!guarded.length || !product.length) return [];
  const message = `A branch must not change the gate and product code together (product: ${product.slice(0, 3).join(", ")}). Undo the gate change, or put it in its own branch.`;
  const violations = guarded.map((change) => ({ file: touched(change)[0], line: 1, text: "", message }));
  return [{ rule: "gate-protection", violations }];
}

function findFixesWithoutTest(root, base, changes, readOld, readNew) {
  const testPart = (text) => text.slice(text.search(/#\[cfg\(test\)\]/)).trim();
  const changesTest = ({ old, new: file }) => {
    if (!file) return false;
    if (TEST_FILE.test(file)) return true;
    if (!file.endsWith(".rs") || !readNew(file).includes("#[cfg(test)]")) return false;
    const before = old ? readOld(old) : "";
    return !before.includes("#[cfg(test)]") || testPart(before) !== testPart(readNew(file));
  };
  if (changes.some(changesTest)) return [];
  const isCommit = git(["cat-file", "-t", base], { cwd: root }) === "commit";
  const range = isCommit ? `${base}..HEAD` : "HEAD";
  const log = git(["log", "--no-merges", "--name-only", "--format=%x01%h%x00%s%x00%b%x00", range], { cwd: root });
  const violations = log.split("\x01").slice(1).flatMap((entry) => {
    const [commit, subject, body, files] = entry.split("\0");
    const isFix = /^fix(es|ed)?\b/i.test(subject);
    const hasProduct = files.split("\n").filter(Boolean).some((file) => !NOT_PRODUCT.test(file));
    if (!isFix || !hasProduct || /^No-Test:\s*\S/m.test(body)) return [];
    const message = `The commit "${subject}" has no test. Add a test that fails without the fix. If no test is possible, add the line "No-Test: <reason>" to the commit message.`;
    return [{ file: commit, line: 0, text: subject, message }];
  });
  return violations.length ? [{ rule: "fix-without-test", violations }] : [];
}

function runStep(root, step) {
  const started = performance.now();
  return new Promise((resolve, reject) => {
    const cwd = path.join(root, step.cwd ?? "");
    const child = spawn(step.run, { cwd, shell: true, stdio: ["ignore", "pipe", "pipe"] });
    const chunks = [];
    child.stdout.on("data", (chunk) => chunks.push(chunk));
    child.stderr.on("data", (chunk) => chunks.push(chunk));
    child.on("error", (error) => reject(new GateError(`Step "${step.name}" did not start in ${cwd}: ${error.message}`)));
    child.on("close", (status, signal) => {
      const tail = Buffer.concat(chunks).toString().trimEnd().split("\n").slice(-TAIL_LINES).join("\n");
      if (status === 126 || status === 127) {
        reject(new GateError(`Step "${step.name}" needs a command that is missing (${step.run}):\n${tail}`));
      } else {
        resolve({ name: step.name, run: step.run, ok: status === 0, exit: status ?? signal, ms: Math.round(performance.now() - started), tail });
      }
    });
  });
}

function validateAgainstRepository(config, rules, files) {
  const unknown = Object.keys(config.rules).find((id) => !rules.ids.has(id));
  if (unknown) throw new GateError(`gate.json names the unknown rule "${unknown}". Known rules: ${[...rules.ids].sort().join(", ")}.`);
  for (const { from } of config.boundaries) {
    const linted = files.filter((file) => LINTED.test(file) && matcher([from])(file));
    if (linted.length && !linted.some((file) => SCRIPT.test(file))) {
      throw new GateError(`The boundary from "${from}" has no TypeScript or JavaScript file. Boundaries work only for those languages.`);
    }
  }
}

async function runGate({ root, config, rules, mode, baseRef }) {
  const started = performance.now();
  const scratch = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), "foundations-gate-"));
  try {
    const working = captureWorkingTree(root, scratch);
    validateAgainstRepository(config, rules, listFiles(root, working.tree, working.env));
    const base = findBase(root, baseRef, working.tree);
    const changes = listChanges(root, base, working);
    const readFrom = (treeish) => (file) => git(["cat-file", "blob", `${treeish}:${file}`], { cwd: root, env: working.env });
    const contents = [readFrom(base), readFrom(working.tree)];
    const proofs = await proveProjectRules(root, config, scratch);
    const scan = await scanBothSides({ root, scratch, config, rules, base, working, changes });
    const { notes } = scan;
    const isIntroduction = gitOrNull(["cat-file", "-e", `${base}:.gate`], { cwd: root }) === null;
    if (isIntroduction) notes.push("The rule gate-protection did not run, because the base has no .gate folder.");
    const findings = [
      ...(isIntroduction ? [] : findGateTampering(changes)),
      ...proofs,
      ...findIncreases(scan, changes),
      ...groupByRule(scan.onAddedLines),
      ...findLargeFiles(changes, config, ...contents),
      ...findFixesWithoutTest(root, base, changes, ...contents),
    ].filter(({ rule }) => config.rules[rule] !== "off");
    const lintMs = Math.round(performance.now() - started);
    const touched = changes.flatMap((change) => [change.old, change.new]).filter(Boolean);
    const steps = [];
    for (const step of mode === "full" ? [...config.fast, ...config.full] : config.fast) {
      if (!step.paths || touched.some(matcher(step.paths))) steps.push(await runStep(root, step));
      else notes.push(`The step ${step.name} did not run, because no changed file matches its paths.`);
    }
    const ok = !findings.length && steps.every((step) => step.ok);
    return { ok, mode, base, changedFiles: changes.length, lintMs, ms: Math.round(performance.now() - started), findings, steps, notes };
  } finally {
    fs.rmSync(scratch, { recursive: true, force: true });
  }
}

function formatFinding({ rule, before, after, violations }) {
  const count = after === undefined ? "" : `: ${after} now, ${before} before`;
  const shown = violations.slice(0, SHOWN_PER_RULE);
  const groups = Object.values(Object.groupBy(shown, ({ message }) => message)).flatMap((group) => [
    ...group.map(({ file, line, text }) => `  ${line ? `${file}:${line}` : file}  ${text.slice(0, 120)}`.trimEnd()),
    `    Fix: ${group[0].message}`,
  ]);
  const rest = violations.length > shown.length ? [`  and ${violations.length - shown.length} more`] : [];
  return [`RED ${rule}${count}`, ...groups, ...rest].join("\n");
}

function formatStep({ name, run, ok, exit, ms, tail }) {
  const seconds = (ms / 1000).toFixed(1);
  if (ok) return `ok  ${name} (${seconds} s)`;
  return [`RED step ${name}: exit ${exit} after ${seconds} s (${run})`, ...tail.split("\n").map((line) => `  ${line}`)].join("\n");
}

function formatReport(report) {
  const summary = `gate ${report.mode}: ${report.ok ? "green" : "RED"}. ${report.changedFiles} changed files since ${report.base.slice(0, 10)}, rules ${(report.lintMs / 1000).toFixed(1)} s, total ${(report.ms / 1000).toFixed(1)} s`;
  return [...report.findings.map(formatFinding), ...report.steps.map(formatStep), ...report.notes.map((note) => `NOTE ${note}`), summary].join("\n");
}

function parseArguments(rest) {
  let baseRef;
  while (rest.length) {
    const flag = rest.shift();
    if (flag === "--base" && rest.length) baseRef = rest.shift();
    else if (flag !== "--json") throw new GateError(`Unknown argument ${flag}. ${USAGE}`);
  }
  return { baseRef };
}

function runVerify(root, { verify }, args) {
  if (!verify) {
    throw new GateError('gate.json has no "verify" command. Use the create-verify skill to make one for this repository.');
  }
  const cwd = path.join(root, verify.cwd ?? "");
  const child = spawn("/bin/sh", ["-c", `${verify.run} "$@"`, "verify", ...args], { cwd, stdio: "inherit" });
  return new Promise((resolve, reject) => {
    child.on("error", (error) => reject(new GateError(`The verify command did not start in ${cwd}: ${error.message}`)));
    child.on("close", (status) => resolve(status ?? 1));
  });
}

async function runCommand([mode, ...rest], asJson) {
  if (!["fast", "full", "verify", "help"].includes(mode)) throw new GateError(USAGE);
  const root = git(["rev-parse", "--show-toplevel"], { cwd: GATE_DIR });
  const config = readConfig(root);
  if (mode === "verify") return runVerify(root, config, rest);
  const rules = readRules(root);
  if (mode === "help") {
    console.log(formatHelp(config, rules));
    return 0;
  }
  const report = await runGate({ root, config, rules, mode, ...parseArguments(rest) });
  console.log(asJson ? JSON.stringify(report) : formatReport(report));
  return report.ok ? 0 : 1;
}

const commandLine = process.argv.slice(2);
const asJson = ["fast", "full"].includes(commandLine[0]) && commandLine.includes("--json");
try {
  process.exitCode = await runCommand(commandLine, asJson);
} catch (error) {
  const reason = error instanceof GateError ? error.message : error.stack;
  if (asJson) console.log(JSON.stringify({ ok: false, error: reason }));
  else console.error(`The gate could not run. ${reason}`);
  process.exitCode = 2;
}
