# IPC patterns and state

[Arguments, results and errors](#arguments-results-and-errors) · [Managed state and async work](#managed-state-and-async-work) · [Channels](#channels) · [Events](#events) · [Raw bytes](#raw-bytes)

Use a command for a request with one answer, a channel for a sequence in order, and events for small notifications that may have many consumers. Register each command in the application's single handler and [manifest](capabilities-reference.md). The following fragments are independent.

## Arguments, results and errors

Pass top-level arguments in camelCase by default, e.g. `invoke('add_item', { itemId: 7 })` for `item_id`. A command can override this with `#[tauri::command(rename_all = "snake_case")]`. Apply Serde attributes separately to nested DTOs. Treat values as untrusted even with TS types. Keep injected arguments such as `State`, `AppHandle`, `Webview` and `CommandScope` out of JS.

```rust
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Calculation {
    left_value: i32,
    right_value: i32,
    operation: Operation,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Operation {
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum CalcError {
    DivisionByZero,
    Overflow,
}

#[tauri::command]
fn calculate(input: Calculation) -> Result<i32, CalcError> {
    let (a, b) = (input.left_value, input.right_value);
    match input.operation {
        Operation::Add => a.checked_add(b),
        Operation::Sub => a.checked_sub(b),
        Operation::Mul => a.checked_mul(b),
        Operation::Div if b == 0 => return Err(CalcError::DivisionByZero),
        Operation::Div => a.checked_div(b),
    }
    .ok_or(CalcError::Overflow)
}
```

```typescript
import { invoke } from '@tauri-apps/api/core';

export async function calculateExample(): Promise<number> {
  try {
    return await invoke<number>('calculate', {
      input: { leftValue: 10, rightValue: 5, operation: 'div' }
    });
  } catch (reason: unknown) {
    if (reason === 'division_by_zero') throw new Error('Choose a nonzero divisor');
    throw new Error('Calculation unavailable');
  }
}
```

Serialize safe public error codes. Use `thiserror` internally when useful and map causes at IPC boundaries. Avoid returning raw paths, URLs, credentials or provider errors. A rejected Promise needs a catch at the UI boundary. Test malformed payloads and missing commands. Model large integers as strings for JS when they may exceed safe integer precision.

## Managed state and async work

Use immutable managed data for read-only state, atomics for independent counters, short locks for simple shared mutations and a bounded worker for slow or stateful tasks. Register the exact type with `.manage(Counter::default())`. Use `try_state` from `tauri::Manager` for optional state.

```rust
#[derive(Default)]
struct Counter(std::sync::Mutex<u32>);

#[tauri::command]
fn increment(state: tauri::State<'_, Counter>) -> Result<u32, &'static str> {
    let mut count = state.inner().0.lock().map_err(|_| "state_unavailable")?;
    *count = count.checked_add(1).ok_or("overflow")?;
    Ok(*count)
}
```

Prefer owned input for async commands. Borrowed parameters such as `State<'_, T>` can be used with a suitable `Result` return. Keep futures Send. Copy the data or clone a handle inside a short scope, release guards before awaiting, and verify revisions when applying results. Use `tauri::async_runtime::spawn_blocking` for blocking work. Handle task errors separately from domain errors. Bound job admission before spawning. Cancellation of an awaiting future need not stop a worker.

## Channels

Use a channel passed explicitly by the caller. It can stay active after command return while Rust holds a sender. `Channel::send` accepts an `IpcResponse` such as a serializable value. Standard Serde enum representations also work. A tagged union makes the TS contract easy to inspect.

```rust
#[derive(serde::Serialize)]
#[serde(tag = "event", content = "data", rename_all = "camelCase")]
enum Progress {
    Advanced { percent: u8 },
    Complete,
}

#[tauri::command]
async fn demo_progress(on_event: tauri::ipc::Channel<Progress>) -> Result<(), &'static str> {
    for percent in [25, 50, 75] {
        on_event
            .send(Progress::Advanced { percent })
            .map_err(|_| "receiver_closed")?;
    }
    on_event
        .send(Progress::Complete)
        .map_err(|_| "receiver_closed")
}
```

```typescript
import { Channel, invoke } from '@tauri-apps/api/core';

type Progress = { event: 'advanced', data: { percent: number } } | { event: 'complete' };

export async function track(render: (value: number) => void): Promise<void> {
  const events = new Channel<Progress>();
  let done = false;
  events.onmessage = item => {
    if (done) return;
    if (item.event === 'complete') {
      done = true;
    } else {
      render(Math.max(0, Math.min(99, item.data.percent)));
    }
  };
  try {
    await invoke<void>('demo_progress', { onEvent: events });
  } finally {
    done = true;
  }
  render(100);
}
```

Only a resolved invoke authorizes 100%. The complete message stops intermediate updates. Close the callback on either outcome, including a transport failure. Verify a duplicate completion, an early 100% progress update and late data never repeat the final render. A rejected command must not manufacture a completion.

For long tasks associate a job ID with the actual caller, add a separate owner-checked cancel command, signal cancellation on teardown, and bound both message rate and queued bytes. Treat a failed send as a cancellation signal where appropriate. Handle cancellation explicitly even if sends succeed.

See [the cancellable job](lifecycle-and-jobs.md) and [React cleanup](react-and-typescript.md) for admission, early cancellation, revision conflicts and late completion.

## Events

`emit` broadcasts even when invoked on a window. Target a trusted destination with `emit_to`. Keep payloads free of secrets. Event data has no fine-grained ACL. A JS listener needs listen/unlisten permissions. Emit grants are separate. Treat messages from JS as untrusted and reserve privileged work for authenticated commands.

```rust
use tauri::{Emitter, EventTarget};

fn refresh_editor(app: &tauri::AppHandle) -> tauri::Result<()> {
    app.emit_to(EventTarget::webview_window("main"), "document-changed", ())
}
```

```typescript
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';

export async function watchDocument(refresh: () => void): Promise<() => void> {
  return getCurrentWebviewWindow().listen('document-changed', () => refresh());
}
```

The default JS `listen` target is `Any`. In Tauri 2.13 a globally subscribed sibling with listen permission may receive a directed event. Only send a non-sensitive invalidation signal. Fetch the document via an independently authorized, owner-checked command. Test an exact recipient (one delivery), an unrelated explicit target (none), a global listener (can receive) and a context with no listen grant (subscription denied). Inspect overlapping grants including `core:default`. For this example grant `core:event:allow-listen` and `core:event:allow-unlisten` only to the intended listener.

[Listener matching](https://docs.rs/crate/tauri/2.13.0/source/src/event/listener.rs) · [Default JS target](https://v2.tauri.app/reference/javascript/api/namespaceevent/)

Subscribe before starting work. Await the registration, store the disposer and call it on teardown. If unmounted before registration resolves, dispose immediately when it resolves. In Rust import `tauri::Listener` for `listen`, retain the listener ID and call `unlisten` on removal. Test the target, a sibling and a second window. Do not rely on an event for acknowledgment.

## Raw bytes

Use `tauri::ipc::Response` for authorized binary output and a typed array as the whole invoke body for raw input. A narrow, side-effect-free example follows. The bound here protects application work after IPC deserialization. Apply limits at the producer too.

```rust
#[tauri::command]
fn echo_bytes(request: tauri::ipc::Request<'_>) -> Result<tauri::ipc::Response, &'static str> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err("binary_required");
    };
    if data.len() > 4096 {
        return Err("too_large");
    }
    Ok(tauri::ipc::Response::new(data.clone()))
}
```

Call `await invoke<ArrayBuffer>('echo_bytes', new Uint8Array([1, 2, 3]))`. Test platform support, particularly Android where raw request bodies are restricted. Avoid turning this into a generic path-based read or write command.

[Calling Rust](https://v2.tauri.app/develop/calling-rust/) · [Calling the frontend](https://v2.tauri.app/develop/calling-frontend/) · [State](https://v2.tauri.app/develop/state-management/) · [Channel](https://docs.rs/tauri/2.13.0/tauri/ipc/struct.Channel.html) · [Emitter](https://docs.rs/tauri/2.13.0/tauri/trait.Emitter.html)
