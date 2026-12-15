# Python

## One class for each state
```python
# Bad: status and the optional fields can disagree
@dataclass
class Job:
    status: str
    result: Report | None = None
    error: str | None = None

# Good
@dataclass(frozen=True)
class Done:
    report: Report

@dataclass(frozen=True)
class Failed:
    reason: str

Job = Queued | Running | Done | Failed
```
Use `match` and end with `case _: assert_never(job)`, so that the type checker finds a new state.

## No dict through the program
```python
# Bad: each function guesses the keys
def price(order: dict) -> float:
    return order["items"][0].get("price", 0)

# Good: parse one time at the boundary
order = Order.model_validate_json(body)
```
Use the library that the repository has. Inside the program, a frozen dataclass is sufficient. `NewType("AuditId", str)` stops a mix of ids.

## A default must not hide missing data
```python
# Bad: an absent meter is now a consumption of 0
kwh = row.get("kwh", 0)

# Good
kwh = parse_kwh(row)
```
`parse_kwh` raises an error with the row number, or returns a type that says that the value is missing. Use `Decimal` for money.

## Pure core
```python
# Bad: the rule needs a database and the clock
def is_overdue(invoice_id):
    return db.get(invoice_id).due < date.today()

# Good
def is_overdue(invoice: Invoice, today: date) -> bool:
    return invoice.due < today
```
No input or output and no configuration at import time.

## Errors
```python
# Bad: nobody knows which row
except ValueError:
    raise ImportFailed("invalid file")

# Good
except ValueError as error:
    raise ImportFailed(f"sheet {sheet!r}, row {row}: {value!r} is not a number") from error
```
Catch the exact error, only where a decision is possible. Put only the line that can fail into `try`.

## Keyword arguments
```python
# Bad
export(audit, True, False)

# Good
def export(audit: Audit, *, format: Format) -> Path: ...
```
If a flag selects between two bodies, write two functions.

## Async
```python
# Bad: the task can disappear, and nobody sees its error
asyncio.create_task(sync(account))

# Good
async with asyncio.TaskGroup() as group:
    for account in accounts:
        group.create_task(sync(account))
```
- A blocking call (`requests`, a large file, pandas) stops the event loop. Use `asyncio.to_thread`.
- Use `asyncio.Queue(maxsize=...)` and a semaphore for a list from outside.
- Do not stop `CancelledError`. Clean up in `finally`.
- Do not hold a lock or a transaction across a network call.

## Safe to run again
```python
# Bad: a stop in the middle leaves half a file
path.write_text(report)

# Good
temporary = path.with_suffix(".tmp")
temporary.write_text(report)
os.replace(temporary, path)
```
A job that stopped in the middle continues from the state that exists, not from a counter in memory.

## Tests
Use real objects and `tmp_path`. `patch("module.helper")` fixes the test to the internals. Write the expected number from the requirement or a manual calculation, never from the function under test.
