# Rust

## Enum with data
```rust
// Bad: running with no pid is possible
struct Job { running: bool, pid: Option<u32>, exit: Option<i32> }

// Good
enum Job { Queued, Running { pid: u32 }, Done { exit: i32 } }
```
Match each variant. `_ =>` hides the next variant.

## Newtype with one constructor
```rust
// Bad: each function must check the number again
fn listen(port: u16) { /* ... */ }

// Good
pub struct Port(u16);

impl TryFrom<u16> for Port {
    type Error = PortError;
    fn try_from(raw: u16) -> Result<Self, PortError> {
        if raw < 1024 { return Err(PortError::Reserved(raw)); }
        Ok(Self(raw))
    }
}
```
Keep the field private. Use `#[serde(try_from = "u16")]`, so that serde cannot go around the check.

## Errors: types for decisions, context for people
```rust
// Bad: "No such file or directory", but which file?
let text = fs::read_to_string(path)?;

// Good
let text = fs::read_to_string(path).with_context(|| format!("read profile {}", path.display()))?;
```
A library returns an error enum if the caller makes a decision with it. The binary adds context and reports one time. Do not log an error and also return it.

## No lock across an await
```rust
// Bad: all others wait for the network
let mut cache = cache.lock().await;
let page = fetch(&url).await?;
cache.insert(url, page);

// Good
let page = fetch(&url).await?;
cache.lock().await.insert(url, page);
```
If read and write must be one step, give the state to one task and send it messages.

## Bounded channels
```rust
// Bad: a slow receiver fills the memory
let (tx, rx) = mpsc::unbounded_channel();

// Good: decide what occurs when it is full
let (tx, rx) = mpsc::channel(64);
```

## Cancellation
```rust
// Bad: the timer drops a read that is half complete, and its bytes are lost
tokio::select! {
    result = stream.read_exact(&mut header) => handle(result?),
    _ = tick.tick() => ping().await,
}

// Good: the framed reader keeps the part that it has
tokio::select! {
    frame = frames.next() => handle(frame),
    _ = tick.tick() => ping().await,
}
```
A future can stop at each `await`.
- Do not keep data half written across an `await`. Write to a temporary file and rename it.
- Keep each `JoinHandle`. Use a `JoinSet` and a cancellation token, so that a stop waits for the tasks.

## Blocking work
Long calculation or blocking file access in an async task stops the other tasks of its thread. Use `spawn_blocking`.

## Borrow first
A `clone()` that only makes the compiler quiet often shows state with no clear owner. Find the owner first. `Arc<Mutex<_>>` in many structs is shared mutable state with more letters.

## Traits
A trait with one implementation is indirection. Use the type. Add a trait when there is a second real implementation, or for a system outside the product.

## Tests
Test through the public function. For a parser or a state change, use a property test: decode of encode gives the input, or no sequence of events gets to a forbidden state. Pass the clock in, do not sleep.
