# SQL and migrations

The examples are for PostgreSQL. For another engine, check that the same function exists.

## The database keeps the rule
```sql
-- Bad: only the application knows the states
status text, sent_at timestamptz

-- Good
status text NOT NULL CHECK (status IN ('draft', 'sent')),
sent_at timestamptz,
CHECK ((status = 'sent') = (sent_at IS NOT NULL))
```
Use `NOT NULL`, `UNIQUE`, `FOREIGN KEY` and `CHECK` for each rule that must always be true. A check in the application loses against two requests at the same time.

## Do not store what you can calculate
A total in the parent row disagrees with its lines after the first error. Use a view. If a measurement shows that it is too slow, store it and name the one writer.

## One statement, not read and then write
```sql
-- Bad: two requests read the same balance
SELECT balance FROM account WHERE id = $1;
UPDATE account SET balance = $2 WHERE id = $1;

-- Good: zero rows means that there was not sufficient money
UPDATE account SET balance = balance - $2 WHERE id = $1 AND balance >= $2 RETURNING balance;
```
If the calculation must be in the application, use `SELECT ... FOR UPDATE`, or a version column in the `WHERE`.

## Safe to run again
```sql
-- Bad: a retry pays two times
INSERT INTO payment (amount) VALUES ($1);

-- Good
INSERT INTO payment (request_id, amount) VALUES ($1, $2) ON CONFLICT (request_id) DO NOTHING;
```
The key comes from the caller, so a retry has the same key.

## A queue
```sql
-- Bad: two workers take the same job, and a job of a dead worker stays forever
SELECT id FROM job WHERE state = 'queued' LIMIT 1;

-- Good
UPDATE job SET state = 'running', lease_until = now() + interval '5 minutes'
WHERE id = (
  SELECT id FROM job
  WHERE state = 'queued' OR (state = 'running' AND lease_until < now())
  ORDER BY created_at LIMIT 1 FOR UPDATE SKIP LOCKED
) RETURNING *;
```
Another worker can take the job after the lease. Thus the job itself must be safe to run again.

## Transactions are short
No network call in a transaction. To change a row and send a message together, write the message into an outbox table in the same transaction. A worker sends it.

## Migrations in steps
The old and the new version of the application run at the same time during a deployment. Thus `ALTER TABLE ... RENAME COLUMN` in one deployment breaks the old version.

1. Add the new column with no constraint.
2. Write both columns. Fill the old rows in small groups.
3. Read the new column. Add the constraint.
4. Delete the old column in a later deployment. Do this step: agents copy an old column that stays.

On a large table, use `CREATE INDEX CONCURRENTLY`, and `NOT VALID` followed by `VALIDATE CONSTRAINT`. Never change a migration that ran. Add a new one.

## NULL
`NOT IN (subquery)` gives no rows if the subquery has one NULL. Use `NOT EXISTS`. `count(column)` ignores NULL. Decide what NULL means, or use `NOT NULL`.

## Tests
Use the real database engine, not a replacement. Test a constraint with a row that it must refuse. Test a migration on a copy with old rows, not on an empty database.
