<!-- foundations-gate:start -->
## Gate

- `node .gate/gate.mjs fast`: rules and quick checks. Run it after each change.
- `node .gate/gate.mjs full`: all checks. CI runs it. Run it before you say that the work is complete.
- `node .gate/gate.mjs verify`: uses the real app to prove that a feature works.

Before you write or change code, read the skill `foundations:patterns` (Claude Code) or `.gate/patterns/SKILL.md` (all other agents). The content is the same.

`node .gate/gate.mjs help` lists the steps and rules of this repository. `gate.json` and `gate-rules/` hold the project content. Do not edit `.gate/`.
<!-- foundations-gate:end -->
