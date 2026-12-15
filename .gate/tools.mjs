import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { GateError } from "./config.mjs";

const PACKAGES = {
  "ast-grep": "@ast-grep/cli 0.51.4",
  oxlint: "oxlint 1.98.0 and oxlint-tsgolint 7.0.2009",
};

export function findTool(root, config, name) {
  const workDirs = new Set(["", ...[...config.fast, ...config.full].map((step) => step.cwd ?? "")]);
  const candidates = [
    ...[...workDirs].map((dir) => path.join(root, dir, "node_modules/.bin", name)),
    ...(process.env.PATH ?? "").split(path.delimiter).map((dir) => path.join(dir, name)),
  ];
  const found = candidates.find((file) => fs.existsSync(file));
  if (!found) {
    throw new GateError(`${name} is missing. Add ${PACKAGES[name]} (this exact version) to the development dependencies of this repository and install them.`);
  }
  return found;
}

export function runTool(tool, args, cwd, reportCodes = [0, 1]) {
  const env = { ...process.env, PATH: `${path.dirname(tool)}${path.delimiter}${process.env.PATH}` };
  return new Promise((resolve, reject) => {
    const child = spawn(tool, args, { cwd, env, stdio: ["ignore", "pipe", "pipe"] });
    const output = { stdout: [], stderr: [] };
    child.stdout.on("data", (chunk) => output.stdout.push(chunk));
    child.stderr.on("data", (chunk) => output.stderr.push(chunk));
    child.on("error", (error) => reject(new GateError(`${tool} did not start: ${error.message}`)));
    child.on("close", (status) => {
      const stdout = Buffer.concat(output.stdout).toString();
      const stderr = Buffer.concat(output.stderr).toString();
      const name = path.basename(tool);
      if (!reportCodes.includes(status) || /^ERROR/m.test(stderr)) {
        reject(new GateError(`${name} failed with exit ${status}: ${(stderr || stdout).trim().slice(0, 2000)}`));
      } else {
        resolve({ stdout, name });
      }
    });
  });
}
