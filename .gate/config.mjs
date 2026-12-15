export class GateError extends Error {}

function globToRegExp(glob) {
  const source = glob.replace(/\*\*\/|\/\*\*$|\*\*|[*?{},]|[.+^$()|[\]\\]/g, (token) => {
    const known = { "**/": "(.*/)?", "/**": "(/.*)?", "**": ".*", "*": "[^/]*", "?": "[^/]", "{": "(", "}": ")", ",": "|" };
    return known[token] ?? `\\${token}`;
  });
  return new RegExp(`^${source}$`);
}

export function matcher(globs = []) {
  const patterns = globs.map(globToRegExp);
  return (file) => patterns.some((pattern) => pattern.test(file));
}

function isListOfText(value) {
  return Array.isArray(value) && value.every((item) => typeof item === "string");
}

function isStepList(value) {
  return (
    Array.isArray(value) &&
    value.every(
      ({ name, run, cwd = "", paths = [], ...rest }) =>
        [name, run, cwd].every((text) => typeof text === "string") && isListOfText(paths) && !Object.keys(rest).length,
    )
  );
}

function isBoundaryList(value) {
  return (
    Array.isArray(value) &&
    value.every(
      ({ from, to, message, ...rest }) =>
        [from, to, message].every((text) => typeof text === "string") && !Object.keys(rest).length,
    )
  );
}

function isVerify({ run, cwd = "", ...rest }) {
  return typeof run === "string" && typeof cwd === "string" && !Object.keys(rest).length;
}

function isRuleSetting(value) {
  return value === "off" || (isListOfText(value?.allow) && Object.keys(value).length === 1);
}

const CONFIG_SHAPE = {
  base: [(value) => typeof value === "string", "a git ref"],
  fast: [isStepList, "a list of { name, run, cwd?, paths? }"],
  full: [isStepList, "a list of { name, run, cwd?, paths? }"],
  verify: [(value) => isVerify(value ?? {}), "{ run, cwd? }"],
  ignore: [isListOfText, "a list of globs"],
  rules: [(value) => Object.values(value ?? 0).every(isRuleSetting), 'an object of "off" or { "allow": [globs] }'],
  maxLines: [Number.isInteger, "a whole number"],
  boundaries: [isBoundaryList, "a list of { from, to, message }"],
};

export function parseConfig(text, source) {
  const config = parseJson(text, source);
  for (const [key, value] of Object.entries(config)) {
    if (!CONFIG_SHAPE[key]) {
      throw new GateError(`${source} has the unknown key "${key}". Known keys: ${Object.keys(CONFIG_SHAPE).join(", ")}.`);
    }
    const [isValid, expected] = CONFIG_SHAPE[key];
    if (!isValid(value)) throw new GateError(`${source}: "${key}" must be ${expected}.`);
  }
  return { fast: [], full: [], ignore: [], rules: {}, maxLines: 600, boundaries: [], ...config };
}

export function parseJson(text, source) {
  try {
    return JSON.parse(text);
  } catch (error) {
    throw new GateError(`${source} gave invalid JSON: ${error.message}\n${text.slice(0, 500)}`);
  }
}
