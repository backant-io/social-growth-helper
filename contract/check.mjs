import path from "node:path";
import { camelCase, createComparer } from "./compare.mjs";
import { readRust } from "./rust.mjs";
import { readCalls } from "./typescript.mjs";

export function checkContract(root) {
  const rust = readRust(path.join(root, "src-tauri/src"));
  const { calls, checker } = readCalls(root);
  const { compare, compareFields, problems, unchecked } = createComparer(checker);

  for (const { name, where, node, args, result } of calls) {
    const command = rust.commands.get(name);
    if (!rust.registered.has(name) || !command) {
      problems.push(`${where} ${name}: this command is not in generate_handler of src-tauri/src/lib.rs`);
      continue;
    }
    const at = `${where} ${name}`;
    const params = command.params.map((param) => ({ ...param, name: camelCase(param.name), type: () => rust.resolve(param.type, command.file) }));
    if (args) compareFields(params, args, { at: `${at}(args)`, node, toRust: true });
    else if (params.some((param) => param.type().kind !== "option")) problems.push(`${at}: Rust needs ${params.map((param) => param.name).join(", ")}`);
    compare(rust.resolve(command.result, command.file), result, { at: `${at} -> result`, node, toRust: false });
  }
  return { callCount: calls.length, problems, unchecked };
}
