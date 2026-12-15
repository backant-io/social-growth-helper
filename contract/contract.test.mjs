import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { afterAll, describe, expect, it } from "vitest";
import { checkContract } from "./check.mjs";
import known from "./known.json";

const root = path.resolve(import.meta.dirname, "..");
const temporary = [];

function checkSample({ rust, web, handler = "save_guide" }) {
  const dir = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), "sgh-contract-"));
  temporary.push(dir);
  fs.mkdirSync(path.join(dir, "src-tauri/src"), { recursive: true });
  fs.mkdirSync(path.join(dir, "src"));
  fs.writeFileSync(path.join(dir, "tsconfig.json"), JSON.stringify({ compilerOptions: { strict: true, lib: ["ES2022"], types: [] }, include: ["src"] }));
  fs.writeFileSync(path.join(dir, "src-tauri/src/lib.rs"), `${rust}\nfn run() { tauri::generate_handler![${handler}]; }`);
  fs.writeFileSync(path.join(dir, "src/api.ts"), `declare function invoke<T>(name: string, args?: object): Promise<T>;\n${web}`);
  return checkContract(dir).problems.map((problem) => problem.replace(/^\S+ /, ""));
}

afterAll(() => temporary.forEach((dir) => fs.rmSync(dir, { recursive: true })));

const RUST = `
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy { None, #[serde(rename = "max_1")] Max1 }
#[derive(Serialize, Deserialize)]
pub struct Guide { pub text: String, pub policy: Policy, pub note: Option<String> }
#[tauri::command]
pub fn save_guide(state: State<'_, AppState>, new_guide: Guide) -> AppResult<Guide> { todo() }`;
const WEB = `
interface Guide { text: string; policy: "none" | "max_1"; note: string | null }
export const save = (newGuide: Guide): Promise<Guide> => invoke<Guide>("save_guide", { newGuide });`;

describe("web calls and Rust commands", () => {
  it("agree on command names, fields and values", { timeout: 30_000 }, () => {
    const { callCount, problems } = checkContract(root);
    const isKnown = (at) => (problem) => problem.includes(` ${at}: `);
    expect(callCount).toBeGreaterThan(150);
    expect(problems.filter((problem) => !Object.keys(known).some((at) => isKnown(at)(problem)))).toEqual([]);
    expect(Object.keys(known).filter((at) => !problems.some(isKnown(at)))).toEqual([]);
  });

  it("accepts a matching pair", () => {
    expect(checkSample({ rust: RUST, web: WEB })).toEqual([]);
  });

  it("reads a command after a function that only one module can use", () => {
    const helper = "pub(in crate::publish) fn approve(id: &str) -> bool { true }\n";
    const rust = RUST.replace("#[tauri::command]", `${helper}#[tauri::command]`).replace("pub text:", "pub body:");
    expect(checkSample({ rust, web: WEB })).toContain("save_guide(args).newGuide.body: Rust needs this field, TypeScript does not send it");
  });

  it("finds the max_1 value that Rust did not accept", () => {
    const rust = RUST.replace('#[serde(rename = "max_1")] ', "");
    expect(checkSample({ rust, web: WEB })).toEqual([
      'save_guide(args).newGuide.policy: TypeScript sends "max_1", Rust accepts only none, max1',
      'save_guide -> result.policy: Rust sends "max1", TypeScript knows only none, max_1',
    ]);
  });

  it("finds a command that is not registered", () => {
    const message = "this command is not in generate_handler of src-tauri/src/lib.rs";
    expect(checkSample({ rust: RUST, web: WEB.replace('"save_guide"', '"save_gide"') })).toEqual([`save_gide: ${message}`]);
    expect(checkSample({ rust: RUST, web: WEB, handler: "other" })).toEqual([`save_guide: ${message}`]);
  });

  it.each([
    ["a renamed field", ["pub text:", "pub body:"], "save_guide(args).newGuide.body: Rust needs this field, TypeScript does not send it"],
    ["a renamed argument", ["new_guide:", "guide:"], "save_guide(args).guide: Rust needs this field, TypeScript does not send it"],
    ["a different type", ["pub text: String", "pub text: u32"], "save_guide(args).newGuide.text: Rust has number, TypeScript has string"],
    ["a null that Rust refuses", ["Option<String>", "String"], "save_guide(args).newGuide.note: TypeScript can send null, Rust does not accept it"],
  ])("finds %s", (_, [before, after], problem) => {
    expect(checkSample({ rust: RUST.replace(before, after), web: WEB })).toContain(problem);
  });
});
