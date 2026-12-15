import fs from "node:fs";
import path from "node:path";
import { GateError, parseJson } from "./config.mjs";
import { findTool, runTool } from "./tools.mjs";

const GATE_DIR = import.meta.dirname;
const UTIL_DIR = path.join(GATE_DIR, "utils");
const PROJECT_DIR = "gate-rules";
const CASES_FAILED = 4;

export const TOOL_MESSAGES = parseJson(fs.readFileSync(path.join(GATE_DIR, "messages.json"), "utf8"), "messages.json");

export const STRICT_RULES = new Set(["no-comment", "no-suppression", "no-skipped-test"]);

export const OWN_RULES = {
  "file-size": "A file above maxLines of gate.json must not grow, and a new file must not be larger.",
  boundary: "The boundaries of gate.json forbid this import.",
  "fix-without-test": "A commit that starts with fix needs a test on the branch, or a line No-Test: <reason>.",
  "syntax-error": "The file must parse.",
};

function coverScriptLanguages(document) {
  const language = /^language:\s*['"]?(typescript|tsx|ts|javascript|jsx|js)['"]?\s*$/im;
  if (!language.test(document)) return [document];
  const tsx = document.replace(language, "language: Tsx");
  if (/\bjsx_/.test(document)) return [tsx];
  return [tsx, document.replace(language, "language: TypeScript").replace(/^id:\s*(\S+)/m, "id: $1.typescript")];
}

const IMPORT_SOURCE_RULE = `id: boundary
language: Tsx
severity: error
message: import
rule:
  kind: string_fragment
  inside:
    kind: string
    any:
      - inside: { any: [{ kind: import_statement }, { kind: export_statement }] }
      - inside:
          kind: arguments
          inside: { kind: call_expression, has: { field: function, regex: '^(import|require)$' } }
`;

function isYaml(file) {
  return /\.ya?ml$/.test(file);
}

function readDocuments(dir, label) {
  return fs
    .readdirSync(dir)
    .filter(isYaml)
    .flatMap((file) =>
      fs
        .readFileSync(path.join(dir, file), "utf8")
        .split(/^---\s*$/m)
        .filter((text) => text.trim())
        .map((text) => ({ source: `${label}/${file}`, text, id: readId(text, `${label}/${file}`) })),
    );
}

function readId(text, source) {
  const id = text.match(/^id:\s*['"]?([^\s'"]+)/m)?.[1];
  if (!id) throw new GateError(`${source} has no id.`);
  return id;
}

export function baseId(id) {
  return id.split(".")[0];
}

export function readRules(root) {
  const shared = readDocuments(path.join(GATE_DIR, "rules"), ".gate/rules");
  const sharedIds = new Set([...shared.map(({ id }) => baseId(id)), ...Object.keys(TOOL_MESSAGES), ...Object.keys(OWN_RULES)]);
  const projectDir = path.join(root, PROJECT_DIR);
  const project = fs.existsSync(projectDir) ? readDocuments(projectDir, PROJECT_DIR) : [];
  for (const { id, source } of project) {
    if (sharedIds.has(baseId(id))) {
      throw new GateError(`${source} uses the id "${id}" of a shared rule. Give the project rule its own id.`);
    }
  }
  return { documents: [...shared, ...project], ids: new Set([...sharedIds, ...project.map(({ id }) => baseId(id))]) };
}

export function writeRules(scratch, { documents }, hasBoundaries) {
  const ruleDir = path.join(scratch, "rules");
  fs.mkdirSync(ruleDir);
  const texts = hasBoundaries ? [...documents.map(({ text }) => text), IMPORT_SOURCE_RULE] : documents.map(({ text }) => text);
  texts.flatMap(coverScriptLanguages).forEach((text, index) => fs.writeFileSync(path.join(ruleDir, `${index}.yml`), text));
  return ruleDir;
}

export function writeAstGrepConfig(dir, settings) {
  const config = path.join(dir, "foundations-sgconfig.yml");
  fs.writeFileSync(config, JSON.stringify({ utilDirs: [UTIL_DIR], ...settings }));
  return config;
}

const CASE_LIST_RULES = `id: list
language: yaml
severity: error
message: list
rule:
  kind: block_mapping_pair
  inside: { kind: block_mapping, inside: { kind: block_node, inside: { kind: document } } }
  all:
    - has: { field: key, regex: '^(valid|invalid)$' }
    - has:
        field: value
        has:
          any:
            - { kind: block_sequence, has: { kind: block_sequence_item } }
            - { kind: flow_sequence, has: { kind: flow_node } }
---
id: malformed
language: yaml
severity: error
message: malformed
rule: { kind: ERROR }
`;

async function findEmptyLists(tool, root, caseFiles) {
  if (!caseFiles.length) return [];
  const { stdout } = await runTool(tool, ["scan", "--inline-rules", CASE_LIST_RULES, "--json=compact", "--", ...caseFiles], root);
  const matches = parseJson(stdout, "ast-grep");
  const malformed = matches.find(({ ruleId }) => ruleId === "malformed");
  if (malformed) throw new GateError(`${malformed.file}:${malformed.range.start.line + 1} is not valid YAML.`);
  return caseFiles.flatMap((file) =>
    ["valid", "invalid"]
      .filter((key) => !matches.some((match) => match.file === file && match.text.startsWith(`${key}:`)))
      .map((key) => ({ file, message: `This file has no "${key}" case. Add at least one.` })),
  );
}

async function runCases(tool, root, scratch, ids) {
  const dir = path.join(scratch, "proofs");
  for (const folder of ["rules", "tests"]) fs.mkdirSync(path.join(dir, folder), { recursive: true });
  for (const id of ids) {
    fs.copyFileSync(path.join(root, PROJECT_DIR, `${id}.yml`), path.join(dir, "rules", `${id}.yml`));
    fs.copyFileSync(path.join(root, PROJECT_DIR, "tests", `${id}.yml`), path.join(dir, "tests", `${id}.yml`));
  }
  const config = writeAstGrepConfig(dir, { ruleDirs: ["rules"], testConfigs: [{ testDir: "tests" }] });
  try {
    const { stdout } = await runTool(tool, ["test", "-c", config, "--skip-snapshot-tests"], dir, [0, CASES_FAILED]);
    if (!stdout.includes(`Running ${ids.length} tests`)) throw new GateError(`ast-grep did not run all rule cases: ${stdout.slice(0, 500)}`);
    return stdout;
  } catch (error) {
    error.message = error.message.replaceAll(path.join(dir, "rules"), PROJECT_DIR).replaceAll(path.join(dir, "tests"), `${PROJECT_DIR}/tests`);
    throw error;
  }
}

function readFailedCases(output) {
  return output
    .split(/^(?=\[(?:Noisy|Missing|Wrong|Error)\]|PASS |FAIL )/m)
    .filter((part) => part.startsWith("["))
    .map((part) => {
      const id = part.match(/(?:rule|Expect) (\S+) to report/)?.[1];
      return { file: `${PROJECT_DIR}/${id}.yml`, message: part.trim().replace(/\s+/g, " ") };
    });
}

export async function proveProjectRules(root, config, scratch) {
  const dir = path.join(root, PROJECT_DIR);
  const files = fs.existsSync(dir) ? fs.readdirSync(dir, { recursive: true }).filter(isYaml).sort() : [];
  if (!files.length) return [];
  const tool = findTool(root, config, "ast-grep");
  const isCase = (file) => path.dirname(file) === "tests";
  const placed = files.filter((file) => [".", "tests"].includes(path.dirname(file)) && file.endsWith(".yml"));
  const rules = placed.filter((file) => !isCase(file));
  const cases = placed.filter(isCase);
  const problems = files
    .filter((file) => !placed.includes(file))
    .map((file) => ({ file, message: "The gate does not read this file. Put a rule in gate-rules/<id>.yml and its cases in gate-rules/tests/<id>.yml." }));
  for (const file of placed) {
    const expected = path.basename(file, ".yml");
    const id = readId(fs.readFileSync(path.join(dir, file), "utf8"), `${PROJECT_DIR}/${file}`);
    if (id !== expected) problems.push({ file, message: `The id is ${id}. It must be ${expected}, the same as the file name.` });
    if (isCase(file) && !rules.includes(`${expected}.yml`)) problems.push({ file, message: "There is no rule for these cases. Delete them or add the rule." });
    if (!isCase(file) && !cases.includes(`tests/${file}`)) problems.push({ file, message: `The rule has no case file. Add gate-rules/tests/${file} with valid and invalid cases.` });
  }
  const named = problems.map(({ file, message }) => ({ file: `${PROJECT_DIR}/${file}`, message }));
  named.push(...(await findEmptyLists(tool, root, cases.map((file) => `${PROJECT_DIR}/${file}`))));
  const badIds = new Set(named.map(({ file }) => path.basename(file, ".yml")));
  const ready = rules.map((file) => path.basename(file, ".yml")).filter((id) => !badIds.has(id));
  if (ready.length) named.push(...readFailedCases(await runCases(tool, root, scratch, ready)));
  if (!named.length) return [];
  return [{ rule: "rule-proof", violations: named.map((problem) => ({ ...problem, line: 1, text: "" })) }];
}
