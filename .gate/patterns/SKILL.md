---
name: patterns
description: Use before writing, changing or reviewing TypeScript, React, Rust, Swift, Python or SQL code that has state, ids, data from outside, retries, concurrency, caching, a migration or tests, and when code grows boolean flags, optional fields, copied state or long condition chains.
---

# Patterns

The gate finds what a linter can find. This skill has the decisions that need judgment. Read the reference of your language before you write the code, and only that one:

- TypeScript and React: [references/typescript.md](references/typescript.md)
- Rust: [references/rust.md](references/rust.md)
- Swift: [references/swift.md](references/swift.md)
- Python: [references/python.md](references/python.md)
- SQL and migrations: [references/sql.md](references/sql.md)

## Decisions in each language

| Question | Answer |
|---|---|
| Can two fields contradict each other? | Use one type with one variant for each state. |
| Do two values have the same primitive type but a different meaning? | Give each its own type, made in one place. |
| Does data come from outside (network, file, database, user, configuration)? | Parse it one time at the boundary into a domain type. Inside, trust the type and do not check again. |
| Who can change this state? | One owner. All others read it or calculate from it. Do not store what you can calculate. |
| Is a rule of the business mixed with input and output? | Move the rule into a pure function. The shell reads, calls it and writes. |
| What occurs if this runs two times, or stops in the middle? | The end state is the same. Read the state that exists and apply only the difference. Give each external effect a key. |
| Who reads this error? | Add what the code tried and the id of the object. Handle an error only where a decision is possible. |
| Does a boolean argument select a behavior? | Write two functions, or a type with named variants. |
| Is there an old and a new way? | Move all callers, then delete the old way in the same change. Keep both only for callers that you do not control. |
| Do two workers write the same thing? | First give each its own place and join on read. Use a lock only if one shared place is necessary. |
| Does this test prove something? | Break the behavior: the test must fail. Change the internals: the test must pass. Take the expected value from the requirement, not from the code. |

## Do not add structure too early

Keep simple code simple. A new type, layer or interface must remove a branch, a copy or a state that cannot exist. An interface with one implementation, or a wrapper that only forwards, removes nothing.

If the repository has a clear pattern of its own, follow it. If that pattern is harmful, tell the owner. Do not add a second one.
