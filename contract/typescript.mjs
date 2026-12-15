import path from "node:path";
import ts from "typescript";

const CALLERS = new Set(["call", "invoke", "invokeCmd"]);

export function readCalls(root) {
  const configFile = path.join(root, "tsconfig.json");
  const { config } = ts.readConfigFile(configFile, ts.sys.readFile);
  const { fileNames, options } = ts.parseJsonConfigFileContent(config, ts.sys, root);
  const program = ts.createProgram(fileNames, options);
  const checker = program.getTypeChecker();
  const calls = [];

  for (const source of program.getSourceFiles().filter(({ fileName }) => fileName.startsWith(path.join(root, "src/")))) {
    const visit = (node) => {
      ts.forEachChild(node, visit);
      if (!ts.isCallExpression(node)) return;
      const callee = checker.getSymbolAtLocation(node.expression);
      const target = callee && callee.flags & ts.SymbolFlags.Alias ? checker.getAliasedSymbol(callee) : callee;
      const isTauri = target?.name === "invoke" && target.declarations?.some((item) => item.getSourceFile().fileName.includes("@tauri-apps/api"));
      const isCaller = ts.isIdentifier(node.expression) && CALLERS.has(node.expression.text);
      if (!isTauri && !isCaller) return;
      const { line } = source.getLineAndCharacterOfPosition(node.getStart());
      const where = `${path.relative(root, source.fileName)}:${line + 1}`;
      const [name, args] = node.arguments;
      if (ts.isStringLiteralLike(name)) {
        const promised = checker.getTypeAtLocation(node);
        calls.push({ name: name.text, where, node, args: args && checker.getTypeAtLocation(args), result: checker.getAwaitedType(promised) });
        return;
      }
      const wrapper = ts.findAncestor(node, ts.isFunctionDeclaration);
      if (!CALLERS.has(wrapper?.name?.text)) throw new Error(`${where} calls a command with a name that is not a literal.`);
    };
    visit(source);
  }
  return { calls, checker };
}
