# Swift

## Enum with associated values
```swift
// Bad: recording and failed can be true together
var isRecording = false
var fileURL: URL?
var error: Error?

// Good
enum Recording { case idle, active(since: Date), finished(URL), failed(RecordingError) }
private(set) var recording: Recording = .idle
```
Use `switch` with no `default`.

## Types for ids
```swift
// Bad: a speaker id fits where a meeting id is necessary
func open(_ id: UUID)

// Good
struct MeetingID: Hashable, Codable { let rawValue: UUID }
func open(_ id: MeetingID)
```
Decode outer data one time into a domain type. Do not send `[String: Any]` through the app.

## One owner in SwiftUI
```swift
// Bad: a copy that does not follow the model
@State private var title: String
init(meeting: Meeting) { _title = State(initialValue: meeting.title) }

// Good
@Binding var title: String
```
`@State` is for state that only this view has. For a draft, name it `draft` and save it with an explicit action. `let` is correct for data that the view only shows.

## An actor can change during an await
```swift
// Bad: two calls see nil and start two downloads
func model() async throws -> Model {
  if let loaded { return loaded }
  let model = try await download()
  loaded = model
  return model
}

// Good: store the task before the await
func model() async throws -> Model {
  if let loading { return try await loading.value }
  let task = Task { try await download() }
  loading = task
  do { return try await task.value } catch { loading = nil; throw error }
}
```
After each `await` in an actor, check your assumptions again.

## Tasks have an owner
```swift
// Bad: continues after the view is gone
.onAppear { Task { await model.refresh() } }

// Good: the view cancels it
.task(id: meeting.id) { await model.refresh(meeting.id) }
```
If you must keep a `Task`, store it and cancel it. A long loop calls `try Task.checkCancellation()`. A `for await` loop holds `self` until the stream ends.

## Bounded streams
```swift
// Bad: the default buffer has no limit
AsyncStream<Buffer> { continuation in start(continuation) }

// Good: decide what to lose
AsyncStream<Buffer>(bufferingPolicy: .bufferingNewest(8)) { continuation in start(continuation) }
```
A realtime audio callback must not lock, allocate or use an actor.

## Errors
```swift
// Bad: the user sees nothing
try? store.save(meeting)

// Good
do { try store.save(meeting) } catch { state = .failed(.save(meeting.id, error)) }
```
`try?` is correct only if the failure has no effect on the user.

## Main actor
Put the state of the interface on `@MainActor`. Do calculation and file access outside it. `@unchecked Sendable` is a promise that the compiler does not check: use an actor, or a value type.

## Tests
Keep decisions in pure functions and value types, with no SwiftUI import. Test these with exact values. Pass a `Clock` in, do not sleep.
