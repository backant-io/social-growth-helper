import { baseId, OWN_RULES, STRICT_RULES, TOOL_MESSAGES } from "./rules.mjs";

export const USAGE = "Usage: node .gate/gate.mjs fast|full [--base <ref>] [--json], verify [args...] or help";

function describeStep({ name, run, cwd, paths }) {
  const limits = [cwd && `in ${cwd}`, paths && `only for ${paths.join(", ")}`].filter(Boolean).join("; ");
  return `  ${name}: ${run}${limits ? ` (${limits})` : ""}`;
}

function describeRule(id, message, setting) {
  const state = setting === "off" ? " (off)" : setting ? ` (allowed in ${setting.allow.join(", ")})` : "";
  return `  ${id}${STRICT_RULES.has(id) ? " (strict)" : ""}${state}: ${message.replace(" {detail}", "")}`;
}

function listOrNone(lines) {
  return lines.length ? lines : ["  none"];
}

export function formatHelp(config, rules) {
  const messages = new Map(Object.entries({ ...TOOL_MESSAGES, ...OWN_RULES }));
  for (const { id, text } of rules.documents) {
    if (!messages.has(baseId(id))) messages.set(baseId(id), text.match(/^message:\s*(.+)$/m)?.[1] ?? "");
  }
  messages.set("file-size", `${OWN_RULES["file-size"]} maxLines is ${config.maxLines}.`);
  messages.set("gate-protection", "A branch must not change the gate and product code together. This rule is always on.");
  messages.set("rule-proof", "Each rule in gate-rules/ needs passing cases in gate-rules/tests/. This rule is always on.");
  const { verify } = config;
  return [
    "node .gate/gate.mjs fast          rules and quick steps, for each change",
    "node .gate/gate.mjs full          fast and all other steps, for CI and before a merge",
    "node .gate/gate.mjs verify [args] uses the real app",
    "node .gate/gate.mjs help          this text",
    "Options of fast and full: --base <remote ref or hash>, --json. Exit: 0 green, 1 red, 2 the gate could not run.",
    "",
    "Steps of fast:",
    ...listOrNone(config.fast.map(describeStep)),
    "More steps of full:",
    ...listOrNone(config.full.map(describeStep)),
    "Verify:",
    ...listOrNone(verify ? [describeStep({ name: "verify", ...verify })] : []),
    "Boundaries:",
    ...listOrNone(config.boundaries.map(({ from, to, message }) => `  ${from} -> ${to}: ${message}`)),
    "Rules (a branch must not increase the count; strict: no violation on an added or changed line):",
    ...[...messages].sort(([a], [b]) => a.localeCompare(b)).map(([id, message]) => describeRule(id, message, config.rules[id])),
    "",
    "gate.json holds the steps, settings and boundaries. gate-rules/ holds the rules of this repository.",
  ].join("\n");
}
