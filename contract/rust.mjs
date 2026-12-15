import fs from "node:fs";
import path from "node:path";

const TOKEN =
  /\/\/[^\n]*|\/\*[\s\S]*?\*\/|\s+|(b?r(#*)"[\s\S]*?"\2|b?"(?:[^"\\]|\\[\s\S])*"|b?'(?:[^'\\]|\\[^']+)'|'\w+|[\w]+|->|=>|::|[^\s\w])/g;
const OPEN = { "(": ")", "[": "]", "{": "}", "<": ">" };
const INJECTED = new Set(["State", "AppHandle", "Window", "WebviewWindow", "Webview"]);
const WRAPPERS = new Set(["Box", "Arc", "Rc"]);
const SCALARS = {
  string: ["String", "str", "PathBuf", "char"],
  number: ["u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "isize", "f32", "f64"],
  boolean: ["bool"],
};
const SERDE_KEYS = new Set(["default", "rename", "rename_all", "alias", "tag", "skip", "skip_serializing_if"]);

function tokenize(source) {
  return [...source.matchAll(TOKEN)].flatMap((match) => (match[1] === undefined ? [] : [match[1]]));
}

function findClose(tokens, start) {
  const open = tokens[start];
  const close = OPEN[open];
  let depth = 0;
  for (let i = start; i < tokens.length; i++) {
    if (tokens[i] === open) depth++;
    else if (tokens[i] === close && --depth === 0) return i;
  }
  throw new Error(`No ${close} for ${open} near ${tokens.slice(start, start + 12).join(" ")}`);
}

function splitList(tokens) {
  const parts = [[]];
  for (let i = 0; i < tokens.length; i++) {
    if (tokens[i] === ",") {
      parts.push([]);
      continue;
    }
    const end = OPEN[tokens[i]] ? findClose(tokens, i) : i;
    parts.at(-1).push(...tokens.slice(i, end + 1));
    i = end;
  }
  return parts.filter((part) => part.length);
}

function skipVisibility(tokens, at) {
  if (tokens[at] !== "pub") return at;
  return tokens[at + 1] === "(" ? findClose(tokens, at + 1) + 1 : at + 1;
}

function takeAttributes(tokens) {
  const attributes = [];
  let at = 0;
  while (tokens[at] === "#") {
    const end = findClose(tokens, at + 1);
    attributes.push(tokens.slice(at + 2, end));
    at = end + 1;
  }
  return { serde: readSerde(attributes), attributes, rest: tokens.slice(skipVisibility(tokens, at)) };
}

function readSerde(attributes) {
  const settings = {};
  for (const attribute of attributes.filter(([name]) => name === "serde")) {
    for (const [key, , value] of splitList(attribute.slice(2, -1))) {
      if (!SERDE_KEYS.has(key)) throw new Error(`The contract check does not know serde(${key}).`);
      settings[key] = value ? value.slice(1, -1) : true;
    }
  }
  return settings;
}

function parseType(tokens) {
  const [first] = tokens;
  if (first === "&") return parseType(tokens.slice(tokens[1]?.startsWith("'") ? 2 : 1));
  if (first === "(") return { name: "tuple", path: [], args: splitList(tokens.slice(1, -1)).map(parseType) };
  if (first === "[") return { name: "Vec", path: [], args: [parseType(tokens.slice(1, -1))] };
  const generic = tokens.indexOf("<");
  const segments = tokens.slice(0, generic < 0 ? undefined : generic).filter((token) => token !== "::");
  const args = generic < 0 ? [] : splitList(tokens.slice(generic + 1, -1)).filter(([token]) => !token.startsWith("'"));
  return { name: segments.at(-1), path: segments.slice(0, -1), args: args.map(parseType) };
}

function parseFields(tokens) {
  return splitList(tokens).map((part) => {
    const { serde, rest } = takeAttributes(part);
    return { name: rest[0], serde, type: parseType(rest.slice(2)) };
  });
}

function parseVariants(tokens) {
  return splitList(tokens).map((part) => {
    const { serde, rest } = takeAttributes(part);
    const fields = rest[1] === "{" ? parseFields(rest.slice(2, -1)) : [];
    return { name: rest[0], serde, fields, isTuple: rest[1] === "(" };
  });
}

function parseFunction(tokens, at) {
  const open = tokens.indexOf("(", at);
  const close = findClose(tokens, open);
  const params = splitList(tokens.slice(open + 1, close)).flatMap((part) => {
    const start = part[0] === "mut" ? 1 : 0;
    const type = parseType(part.slice(start + 2));
    return INJECTED.has(type.name) ? [] : [{ name: part[start], serde: {}, type }];
  });
  const end = tokens.indexOf("{", close);
  const result = tokens[close + 1] === "->" ? parseType(tokens.slice(close + 2, end)) : { name: "tuple", path: [], args: [] };
  return { params, result: result.name.endsWith("Result") ? result.args[0] : result };
}

function parseFile(file, source) {
  const tokens = tokenize(source);
  const types = [];
  const commands = [];
  const uses = [];
  for (let i = 0; i < tokens.length; i++) {
    if (tokens[i] === "use") {
      const end = tokens.indexOf(";", i);
      uses.push(tokens.slice(i + 1, end));
      i = end;
      continue;
    }
    if (tokens[i] !== "#" && !["pub", "struct", "enum", "type"].includes(tokens[i])) continue;
    if (tokens[i] === "#" && tokens[i + 1] !== "[") continue;
    const start = i;
    while (tokens[i] === "#") i = findClose(tokens, i + 1) + 1;
    const declaration = skipVisibility(tokens, i);
    const { serde, attributes, rest } = takeAttributes(tokens.slice(start, declaration + 5));
    if (attributes.some((attribute) => attribute.join("") === "cfg(test)") && rest[0] === "mod" && rest[2] === "{") {
      i = findClose(tokens, tokens.indexOf("{", i));
      continue;
    }
    i = declaration;
    if (tokens[i] === "async") i++;
    const [keyword, name] = tokens.slice(i, i + 2);
    if (keyword === "fn" && attributes.some((attribute) => attribute.join("").startsWith("tauri::command"))) {
      commands.push({ name, file, ...parseFunction(tokens, i) });
    } else if (keyword === "type") {
      const end = tokens.indexOf(";", i);
      if (tokens[i + 2] === "=") types.push({ kind: "alias", name, file, type: parseType(tokens.slice(i + 3, end)) });
    } else if (keyword === "struct" || keyword === "enum") {
      const generics = tokens[i + 2] === "<" ? findClose(tokens, i + 2) + 1 : i + 2;
      if (!OPEN[tokens[generics]]) continue;
      const end = findClose(tokens, generics);
      const body = tokens.slice(generics + 1, end);
      const isTuple = tokens[generics] === "(";
      const derives = attributes.filter(([id]) => id === "derive").flat();
      types.push({ kind: keyword, name, file, serde, derives, isTuple, body });
      i = end;
    } else {
      i = Math.max(start, i - 1);
    }
  }
  return { types, commands, uses };
}

function listRustFiles(dir) {
  return fs
    .readdirSync(dir, { recursive: true })
    .filter((name) => name.endsWith(".rs"))
    .map((name) => path.join(dir, name));
}

function readRegistered(tokens) {
  const at = tokens.indexOf("generate_handler");
  return splitList(tokens.slice(at + 3, findClose(tokens, at + 2))).map((part) => part.at(-1));
}

export function applyCase(name, rule) {
  if (!rule) return name;
  if (rule === "lowercase") return name.toLowerCase();
  if (rule === "snake_case") return name.replace(/(?<!^)([A-Z])/g, "_$1").toLowerCase();
  throw new Error(`The contract check does not know rename_all = "${rule}".`);
}

export function readRust(sourceDir) {
  const files = listRustFiles(sourceDir).map((file) => [file, parseFile(file, fs.readFileSync(file, "utf8"))]);
  const usesOf = new Map(files.map(([file, { uses }]) => [file, uses]));
  const types = files.flatMap(([, parsed]) => parsed.types);
  const commands = new Map(files.flatMap(([, parsed]) => parsed.commands.map((command) => [command.name, command])));
  const registered = new Set(readRegistered(tokenize(fs.readFileSync(path.join(sourceDir, "lib.rs"), "utf8"))));

  const moduleOf = (file) => path.relative(sourceDir, file).replace(/(\/mod)?\.rs$/, "").split("/");

  function find({ name, path: prefix }, from) {
    const known = types.filter((type) => type.name === name);
    const inFile = known.filter(({ file }) => file === from);
    if (!prefix.length && inFile.length === 1) return inFile[0];
    if (known.length <= 1) return known[0];
    const here = moduleOf(from);
    const imported = prefix.length ? prefix : usesOf.get(from).find((use) => use.includes(name)) ?? here;
    const hint = imported.flatMap((part) => (part === "super" ? here.slice(0, -1) : part === "self" ? here : [part]));
    const matches = known.filter(({ file }) => moduleOf(file).every((part) => hint.includes(part)));
    if (matches.length !== 1) throw new Error(`The type ${name} in ${from} has ${known.length} definitions and no clear import.`);
    return matches[0];
  }

  function resolve(type, from) {
    const { name, args } = type;
    const nested = (arg) => () => resolve(arg, from);
    for (const [kind, names] of Object.entries(SCALARS)) if (names.includes(name)) return { kind };
    if (name === "Value") return { kind: "any" };
    if (name === "Option") return { kind: "option", item: nested(args[0]) };
    if (WRAPPERS.has(name)) return resolve(args[0], from);
    if (["Vec", "HashSet", "BTreeSet"].includes(name)) return { kind: "list", item: nested(args[0]) };
    if (["HashMap", "BTreeMap"].includes(name)) return { kind: "map", item: nested(args[1]) };
    if (name === "tuple") return args.length ? { kind: "tuple", items: args.map(nested) } : { kind: "nothing" };
    const found = find(type, from);
    if (!found) throw new Error(`The contract check cannot find the Rust type ${name} used in ${from}.`);
    if (found.kind === "alias") return resolve(found.type, found.file);
    const fieldsOf = (fields) => fields.map((field) => ({ ...field, name: field.serde.rename ?? field.name, type: () => resolve(field.type, found.file) }));
    const shared = { name, isSerialized: found.derives.includes("Serialize"), isDeserialized: found.derives.includes("Deserialize") };
    if (found.kind === "struct") {
      if (found.isTuple || found.serde.rename_all) throw new Error(`The contract check does not know the form of struct ${name}.`);
      const fields = fieldsOf(parseFields(found.body));
      return { ...shared, kind: "struct", fields: fields.map((field) => (found.serde.default ? { ...field, serde: { default: true, ...field.serde } } : field)) };
    }
    const variants = parseVariants(found.body).map(({ name: variant, serde, fields, isTuple }) => {
      if (isTuple) throw new Error(`The contract check does not know the form of ${name}::${variant}.`);
      return { tag: serde.rename ?? applyCase(variant, found.serde.rename_all), fields: fieldsOf(fields) };
    });
    return { ...shared, kind: "enum", tagName: found.serde.tag, variants };
  }

  return { commands, registered, resolve };
}
