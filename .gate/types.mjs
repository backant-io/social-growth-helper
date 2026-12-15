import path from "node:path";
import { GateError } from "./config.mjs";

const TYPE_RULES = ["no-floating-promises", "switch-exhaustiveness-check"];
const CONFIG_ERROR = "tsconfig-error";

function makeGoverns(tsconfig, scripts) {
  const dir = path.dirname(tsconfig);
  const isBelow = (file) => dir === "." || file.startsWith(`${dir}/`);
  return scripts.some(isBelow) ? isBelow : () => true;
}

export function compareTypeConfigs({ old, now, isIgnored, oldNameOf, isAddedLine }) {
  const notes = [];
  for (const { file, message } of now.whole.filter(({ rule }) => rule === CONFIG_ERROR)) {
    const governs = makeGoverns(file, now.scripts);
    const checked = now.scripts.find((script) => governs(script) && !isIgnored(script));
    if (checked) {
      throw new GateError(
        `oxlint cannot read ${file}, so the type rules did not run for ${checked}. Install the dependencies or correct the file. ${message}`,
      );
    }
    notes.push(`The type rules did not run for ${file}: oxlint cannot read it. It governs only ignored files.`);
  }
  const broken = [...new Set(old.whole.filter(({ rule }) => rule === CONFIG_ERROR).map(({ file }) => file))];
  const governors = broken.map((file) => makeGoverns(file, old.scripts));
  const hasUnknownPast = ({ rule, file }) =>
    TYPE_RULES.includes(rule) && governors.some((governs) => governs(file) || governs(oldNameOf(file)));
  const unknown = now.whole.filter((violation) => hasUnknownPast(violation) && !isIgnored(violation.file));
  if (broken.length) {
    notes.push(
      `oxlint cannot read ${broken.join(", ")} at the base, so the old type findings are not known. There are ${unknown.length} type findings now. Only those on added lines are red.`,
    );
  }
  const isComparable = (violation) => violation.rule !== CONFIG_ERROR && !hasUnknownPast(violation);
  return {
    notes,
    before: old.whole.filter(isComparable),
    after: now.whole.filter(isComparable),
    onAddedLines: unknown.filter(({ file, line }) => isAddedLine(file, line)),
  };
}
