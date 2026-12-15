# TypeScript and React

## One variant for each state
```ts
// Bad: loading and error can be true together
type Upload = { loading: boolean; url?: string; error?: string };

// Good
type Upload =
  | { kind: "sending"; percent: number }
  | { kind: "ready"; url: string }
  | { kind: "failed"; reason: string };
```
Use `switch (upload.kind)` with no default, so that a new variant gives an error.

## Parse at the boundary, infer the type
```ts
// Bad: the type is a wish
const user = (await response.json()) as User;

// Good: one schema owns the shape
const User = z.object({ id: z.string().brand<"UserId">(), email: z.string() });
type User = z.infer<typeof User>;
const user = User.parse(await response.json());
```
Use the schema library that the repository has. The brand stops an order id in the place of a user id.

## Make the input stronger, not the result weaker
```ts
// Bad
const newest = (sessions: Session[]) => sessions[0]!;

// Good: the caller proves that there is one
const newest = (sessions: [Session, ...Session[]]) => sessions[0];
```
Do this only where the loose type forces `!`, a cast or a throw that "cannot occur".

## Calculate, do not copy
```tsx
// Bad: two owners, one render late
const [visible, setVisible] = useState(items);
useEffect(() => setVisible(items.filter(matches)), [items, matches]);

// Good
const visible = items.filter(matches);
```
To clear a form for another object, give the component a `key`. An effect is only for a system outside React. Work that a click starts goes into the click handler.

## Server data has one owner
Data from the server stays in the query cache. Do not copy it into `useState` or a store. Local state is only what the user did and did not save.

## No flag arguments
```ts
// Bad
save(audit, true, false);

// Good
saveDraft(audit);
publish(audit, { notify: "client" });
```

## Late answers must not win
```ts
// Bad: a slow answer for "a" replaces the answer for "ab"
setResults(await search(text));

// Good
const results = await search(text, { signal: controller.signal });
setResults(results);
```
Cancel the old request when a new one starts. Pass the `signal` through to `fetch`.

## State that changes during an await
```ts
// Bad: two calls read the same balance
const { balance } = await load(id);
await store(id, { balance: balance - amount });

// Good: one atomic operation at the owner
await accounts.withdraw(id, amount);
```
Limit parallel work. `Promise.all` on a list from a user has no limit.

## Errors with context
```ts
// Bad: "Unexpected token", but in which file?
throw error;

// Good
throw new Error(`Import of ${file} failed at row ${row}`, { cause: error });
```
Return a variant for a result that the caller expects (`not-found`). Throw for a defect.

## Test what the user sees
```tsx
// Bad: fixed to the internals
expect(dispatch).toHaveBeenCalledWith({ type: "OPEN_DIALOG" });

// Good
await user.click(screen.getByRole("button", { name: "Delete" }));
expect(screen.getByRole("dialog", { name: "Delete audit?" })).toBeVisible();
```
Replace only systems outside the product. Use the real database and the real router if they can run in the test.
