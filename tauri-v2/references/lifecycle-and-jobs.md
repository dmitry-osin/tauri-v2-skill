# Desktop lifecycle, jobs and recovery

## Practical reference

The [native entry point](../examples/desktop/main.rs), [session state](../examples/desktop/session.rs), [close coordinator](../examples/desktop/lifecycle.rs), [build manifest](../examples/desktop/build.rs) and [capability](../examples/desktop/workbench.json) form a desktop example for Tauri 2.13. The runnable full package places them in `workbench/src-tauri`. The compact package carries source examples only. Use `tauri` with `tray-icon`, `tauri-plugin-dialog` 2.9, `tempfile` 3, serde with derive, serde_json and tauri-build 2.8. The demo has one local `main` window with native Drop disabled. It exposes four app commands and no direct JS file, process, dialog or tray grants.

For real files, checkpointing and detached crash recovery, use the separate [Desk Notes example](document-workflow.md).

Two counters represent revisions of different documents. The task simulates work with forty checkpoints over about four seconds. Use this to test control flow. It has no document parser, user file access or automatic crash recovery. Session data lives in `session-v1.json` under the example app's local data directory. A writer lock excludes concurrent instances. A corrupt or oversized snapshot fails startup without overwriting the original. The example uses a temporary sibling file, a file sync and replacement. Check filesystem durability, directory synchronization, ACL inheritance and metadata separately before adapting it to real documents.

## Startup and normal operation

1. Register plugins in the required order, build the app once, and use `setup` to initialize storage and managed services. Keep expensive initialization off the event thread. If tasks must start early, queue bounded requests until the frontend explicitly declares readiness.
2. Keep the core authoritative for dirty state. Pass `AppHandle` to work that must outlive a borrow. Resolve state with the exact registered type. Do not hold a lock across IPC, dialog calls, disk operations, worker waits or an await point.
3. Acknowledge edits with a new revision. For real editors flush or journal unacknowledged frontend edits before approving shutdown. The sample's button changes a revision in Rust, so the browser has no unsent document buffer.
4. Hide-to-tray is optional. Only hide when a working reopen path exists. Restore minimized windows before showing and focusing. Recreate a destroyed window through a serialized, trusted path if recreation is needed. The workbench keeps its only window until exit. A missing tray leaves the close button usable.
5. On reload or navigation revoke prior document and task ownership. Desktop labels alone are insufficient in a system that reuses them. Pair the label with a core-controlled session generation. The example assumes a single fixed trusted editor for the app lifetime.

## One shutdown coordinator

| Trigger | Action |
|---|---|
| `WindowEvent::CloseRequested` | Prevent the default close synchronously. Hand off to the coordinator. Return from the event loop immediately. |
| `RunEvent::ExitRequested` | Prevent ordinary exit while a decision is outstanding. Allow the final request after approval. Keep the approval transition idempotent. |
| Native menu, tray Quit or Restart | Enter the same coordinator. Do not expose a parallel JS process exit or restart permission. |
| Installation or restart | Resolve saves and obtain approval before installation or requesting restart. `prevent_exit` does not veto `AppHandle::restart`. Do not start the irreversible step in a generic cleanup handler. |
| OS kill, crash or power loss | No prompt is guaranteed. Maintain a separate versioned recovery record for real edits and verify recovery on next launch. |

The first request freezes edits and snapshots the dirty state. The first intent wins. A second request cannot quietly turn a pending Quit into a Restart. Cancel the current prompt before choosing another action. The title names the requested action. Signal cancellation and drain active work with a finite deadline. Use a blocking worker for a blocking dialog. Save all approved revisions before exit. Discard requires an explicit user choice. Closing the prompt, an unrecognized response, a timeout or a write failure must not silently discard edits. Abort the transition and re-enable editing. Persisted state remains available after an unsuccessful save.

For many independent documents a sequence of replacements is not one filesystem transaction. Track each committed revision, preserve recovery copies for uncommitted changes and re-check the edit barrier. Keep the application alive if any required save fails. For an update consume a single approved candidate as described in [distribution](updater-distribution-reference.md).

## Cancellable work

[Lease::admit](../examples/desktop/session.rs) validates the actual calling WebView and reserves a slot before scheduling. The client proposes the next u32 ticket with no gaps. Rust rejects reused or skipped tickets, takes the admitted ticket as the job ID and snapshots revisions. The worker owns the lease until it finishes. Its Drop implementation releases the matching slot even on error. Use atomic cooperative cancellation. Abandoning a JS promise does not stop Rust.

- Require both current owner and job ID for cancellation. Ignore stale responses on the client. A late cancellation can lose to an already committed result.
- Check cancellation between bounded work units and immediately before commit. Test edits racing with completion. A changed revision invalidates the result.
- Avoid unbounded queues. For larger tasks bound bytes, queued jobs, frequency and outstanding progress. A channel send is not proof of rendering. Use explicit acknowledgements when backpressure is required.
- Report progress below 100 until the final operation succeeds. Dropped receivers, cancellation and stale results do not imply success. See the [React consumer](react-and-typescript.md).
- For processes and network work provide a real stop action and a deadline. An atomic flag cannot interrupt a blocking OS call. Do not hold the application hostage to an unbounded join.

Workbench uses one trusted WebView. Keep the sender in managed state across jobs. In channel mode, after admission, parse the serialized `onProgress` string as `JavaScriptChannelId` and bind it to the calling WebView with `channel_on`. Clone the cached sender for the same key so message indices continue in order. Replace it on a new key and release it at exit. Drop the old sender outside the lock. The callback ID does not authorize a job. For multiple clients, scope the cache and job IDs to the authorized owner and page generation. Never share a global sender across independent WebViews.

An ordered channel can wait forever for a missing index. Workbench tracks the last reported percentage in the active lease. On send failure, discard the failed sender and finish that job with `receiver_closed`. Do not reuse the broken sequence. The bridge switches to the application-specific string `"snapshot"` in the same `onProgress` field. The next admitted worker uses no channel. Its current progress is available through `session_view` only for an active job. Keep the same admission, ownership and cancellation checks for both modes. Update the frontend and backend together.

If the frontend misses the reason for a failed send, an unconfirmed result also retires the allocated stream. Rust accepts a known disconnected key in snapshot mode without binding a second sender to that key. Invalid keys still fail. Never replay a job to recover its percentage.

When a progress read reports an empty slot and `lastRun` covers the ticket, pause polling while the terminal reply can still arrive. The eight-second watchdog requests an explicit check. If that check fails or times out, a fresh covering idle read can end the wait with an unconfirmed outcome. Stop the timer and remove the route. An older counter or a different active worker cannot release the pending job.

A missing index may also delay the channel end marker. A permanently missing index can leave one inert callback until the page is destroyed. Detach UI routes, stop sending into that stream, never allocate a succession of replacements and never call private cleanup methods. In a system WebView, measure repeated failures and page teardown. See the [React consumer](react-and-typescript.md) for polling and cleanup.

When a reply is lost, `session_view` can retire an edit or job ticket and return revisions, `lastEdit`, `lastRun` and `activeJob` under the same lock used for admission. Validate both requested counters before moving either. Retiring an old ticket again is harmless. Reject a jump beyond the next number without advancing its partner. This prevents a delayed request from starting after the check. Retiring a ticket leaves an admitted worker running until it releases its lease. Require a matching or later `lastRun` and a null `activeJob` before releasing an unresolved job in the UI. An idle slot alone cannot establish its outcome. Counters live only in this process and assume one trusted editor. They convey no authorization.

Use separate counters for edits and jobs. An outstanding edit must be reconciled before the next edit is allowed, even when React has replaced the component. A pending job from the previous mount is reconciled on the next explicit launch. Give each detached job its own capped read deadline. Never replay a mutation on a timer.

## Acceptance checks

Change both revisions. Close twice, cancel and confirm both are editable. Save and reopen. Discard a later edit and verify the last saved pair. Inject a write error only in disposable storage. Check repeated cancellation, first-tick races, receiver loss, an edit during work and a shutdown during work. Test tray failure and restart on target hardware. For real documents add forced termination, unsent frontend edits and recovery from interrupted writes.

[RunEvent and ExitRequestApi](https://docs.rs/crate/tauri/2.13.0/source/src/app.rs) · [State management](https://v2.tauri.app/develop/state-management/) · [Dialog](https://v2.tauri.app/plugin/dialog/) · [Tray](https://v2.tauri.app/learn/system-tray/)
